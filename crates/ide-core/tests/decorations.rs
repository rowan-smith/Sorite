//! `sorite.decorations` version 2 (EM-005A, ADR 0073): computed
//! decorations from a compiled-in provider bound by an extension, resumed
//! from checkpoints, never guessed, dropped with the extension; theme
//! nesting roles and their precedence.
//!
//! The provider here is synthetic: it colours `(` and `)` by nesting
//! depth and skips `/* ... */` comments that may span lines, so a wrong
//! resume point would give a visibly wrong depth.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, RoleRef, ScanContext, ScanProvider, ScanState,
    Unresolved,
};
use ide_core::config::ConfigPaths;
use ide_core::decorations::{CHECKPOINT_LINES, DecorationKind};
use ide_core::documents::DocumentId;
use ide_core::extensions::{SettingData, SettingLayer};
use ide_core::invalidations::Invalidation;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

/// Depth as two bytes, then 1 while inside a block comment.
#[derive(Debug)]
struct Depth;

const LIMIT: u16 = 200;

fn decode(state: &ScanState) -> (u16, bool) {
    let b = state.bytes();
    (u16::from_le_bytes([b[0], b[1]]), b[2] == 1)
}

fn encode(depth: u16, comment: bool) -> ScanState {
    let [a, b] = depth.to_le_bytes();
    ScanState::new(vec![a, b, u8::from(comment)]).unwrap()
}

impl ScanProvider for Depth {
    fn id(&self) -> &str {
        "sorite.depth/depth"
    }

    fn applies_to(&self, language: &str) -> bool {
        language == "rust"
    }

    fn state_settings(&self) -> &[&str] {
        &["start"]
    }

    fn initial(&self, cx: &ScanContext) -> ScanState {
        encode(u16::try_from(cx.integer("start", 0)).unwrap_or(0), false)
    }

    fn scan(
        &self,
        _cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        mut out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let (mut depth, mut comment) = decode(state);
        let chars: Vec<char> = line.text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let pair = (chars[i], chars.get(i + 1).copied());
            if comment {
                if pair == ('*', Some('/')) {
                    comment = false;
                    i += 1;
                }
            } else if pair == ('/', Some('*')) {
                comment = true;
                i += 1;
            } else if chars[i] == '(' || chars[i] == ')' {
                if chars[i] == ')' {
                    depth = depth.saturating_sub(1);
                }
                if let Some(out) = out.as_deref_mut() {
                    out.push(ComputedDecoration {
                        range: line.start + i..line.start + i + 1,
                        kind: ComputedKind::Foreground(
                            RoleRef::cycling("editor.bracketNesting", usize::from(depth)).unwrap(),
                        ),
                    });
                }
                if chars[i] == '(' {
                    depth += 1;
                    if depth > LIMIT {
                        return Err(Unresolved);
                    }
                }
            }
            i += 1;
        }
        *state = encode(depth, comment);
        Ok(())
    }
}

const EXTENSION: &str = r#"manifest_version = 5
id = "sorite.depth"
name = "Depth"
version = "1.0.0"
activation = ["onLanguage:rust"]

[host]
api = "^0.1"

[[contributes.capabilities]]
contract = "sorite.decorations"
version = 2
provider = "sorite.depth/depth"

[[contributes.settings]]
id = "start"
title = "Starting depth"
value = { integer = { default = 0, min = 0, max = 5 } }

[[contributes.settings]]
id = "label"
title = "Label"
value = { string = { default = "", max_length = 8 } }
"#;

const THIEF: &str = r#"manifest_version = 5
id = "acme.thief"
name = "Thief"
version = "1.0.0"
activation = ["onLanguage:rust"]

[host]
api = "^0.1"

[[contributes.capabilities]]
contract = "sorite.decorations"
version = 2
provider = "sorite.depth/depth"

[[contributes.capabilities]]
contract = "sorite.decorations"
version = 2
provider = "acme.thief/none"
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

/// Lines with nested brackets and multi-line comments.
fn source(lines: usize) -> String {
    let mut text = String::new();
    for n in 0..lines {
        match n % 7 {
            0 => text.push_str("fn f() { (a, (b)) }\n"),
            1 => text.push_str("    ((x\n"),
            2 => text.push_str("    /* (not counted\n"),
            3 => text.push_str("       still ) comment */ y)\n"),
            4 => text.push_str("    )\n"),
            5 => {
                let _ = writeln!(text, "    // line {n} (z)");
            }
            _ => text.push('\n'),
        }
    }
    text
}

fn fixture(lines: usize, settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("big.rs"), source(lines)).unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        config,
        _dir: dir,
    }
}

fn ide(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![EXTENSION.into(), THIEF.into()];
    options.decoration_providers = vec![Arc::new(Depth)];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.work).unwrap();
    ide
}

/// The decorations a scan of the whole document gives for `lines`.
fn reference(text: &str, lines: std::ops::Range<usize>, start: u16) -> Vec<(usize, String)> {
    let doc = ide_core::text::Document::from_text(text);
    let settings = |key: &str| {
        (key == "start").then_some(ide_contracts::decorations::SettingValue::Integer(
            i64::from(start),
        ))
    };
    let cx = ScanContext {
        language: "rust",
        tab_size: 4,
        comments: Default::default(),
        settings: &settings,
    };
    let mut state = Depth.initial(&cx);
    let mut out = Vec::new();
    for n in 0..lines.end.min(doc.len_lines()) {
        let mut line_text = String::new();
        line_text.extend(doc.line(n).unwrap().chunks());
        let line = Line {
            number: n,
            text: line_text.trim_end_matches(['\n', '\r']),
            start: doc.line_to_char(n),
        };
        let mut found = Vec::new();
        Depth.scan(&cx, line, &mut state, Some(&mut found)).unwrap();
        if n >= lines.start {
            out.extend(found);
        }
    }
    out.into_iter()
        .map(|d| match d.kind {
            ComputedKind::Foreground(role) => (d.range.start, role.name()),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn computed(ide: &Ide, doc: DocumentId, lines: std::ops::Range<usize>) -> Vec<(usize, String)> {
    ide.decorations(doc, lines)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Foreground(role)) => {
                Some((d.range.start, role.name()))
            }
            _ => None,
        })
        .collect()
}

/// Poll until `doc`'s decorations are marked drawable (bounded).
fn fill(ide: &mut Ide, doc: DocumentId) -> usize {
    // Turns are bounded by lines and by time, so a slow build needs more.
    for turn in 1..=100_000 {
        ide.poll(Instant::now());
        let marked = ide.take_invalidations().iter().any(
            |i| matches!(i, Invalidation::Decorations { doc: Some(d) } if d.0 == doc_number(doc)),
        );
        if marked {
            return turn;
        }
    }
    panic!("checkpoints never filled");
}

fn doc_number(doc: DocumentId) -> u64 {
    // DocumentId's wire form is its number.
    ide_core::invalidations::document(doc).0
}

#[test]
fn a_provider_is_bound_only_while_its_extension_is_active() {
    let f = fixture(50, "disabled_extensions = [\"sorite.depth\"]\n");
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.work.join("big.rs")).unwrap();
    assert!(ide.decoration_providers().is_empty());
    assert!(computed(&ide, doc, 0..20).is_empty());
    assert!(ide.decoration_caches().is_empty(), "disabled is dead");

    ide.set_extension_enabled("sorite.depth", true).unwrap();
    // Opening a Rust document activated it; binding needs no restart.
    ide.close_document(doc, true).unwrap();
    let doc = ide.open_file(&f.work.join("big.rs")).unwrap();
    assert_eq!(ide.decoration_providers(), ["sorite.depth/depth"]);
    let text = source(50);
    assert_eq!(computed(&ide, doc, 0..20), reference(&text, 0..20, 0));
    assert_eq!(ide.decoration_caches().len(), 1);

    // Another extension cannot bind it, and unknown providers are refused.
    let states = ide.capability_states();
    let thief: Vec<String> = states
        .iter()
        .filter(|s| s.extension == "acme.thief")
        .map(|s| format!("{:?}", s.status))
        .collect();
    assert_eq!(thief.len(), 2, "{thief:?}");
    assert!(thief[0].contains("bound by its own extension"), "{thief:?}");
    assert!(
        thief[1].contains("unknown decoration provider"),
        "{thief:?}"
    );

    // Disabling drops the provider and its caches, with one mark.
    ide.take_invalidations();
    ide.set_extension_enabled("sorite.depth", false).unwrap();
    assert!(ide.decoration_providers().is_empty());
    assert!(ide.decoration_caches().is_empty());
    assert!(
        ide.take_invalidations()
            .contains(&Invalidation::Decorations { doc: None })
    );
    assert!(computed(&ide, doc, 0..20).is_empty());
    // Pattern decorations (version 1) are unaffected.
    assert_eq!(
        ide_core::extensions::contracts::contract("sorite.decorations")
            .unwrap()
            .version,
        3
    );
}

#[test]
fn far_lines_are_omitted_until_checkpoints_reach_them_never_guessed() {
    let lines = 40_000;
    let f = fixture(lines, "");
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.work.join("big.rs")).unwrap();
    let text = source(lines);
    let window = 30_000..30_040;
    // No checkpoint near: omitted, not guessed.
    assert!(computed(&ide, doc, window.clone()).is_empty());
    let turns = fill(&mut ide, doc);
    assert!(turns >= 2, "filled in bounded steps ({turns} turns)");
    assert_eq!(
        computed(&ide, doc, window.clone()),
        reference(&text, window, 0)
    );
    // Rapid scrolling: every answer is either exact or omitted.
    for start in (0..lines).step_by(3_331) {
        let window = start..start + 50;
        let got = computed(&ide, doc, window.clone());
        if !got.is_empty() {
            assert_eq!(got, reference(&text, window, 0), "at {start}");
        }
        ide.poll(Instant::now());
    }
    let (_, _, checkpoints) = ide.decoration_caches()[0].clone();
    assert!(checkpoints >= 30_000 / CHECKPOINT_LINES);
}

#[test]
fn an_edit_before_the_viewport_drops_later_checkpoints_only() {
    let lines = 6_000;
    let f = fixture(lines, "");
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.work.join("big.rs")).unwrap();
    let window = 5_000..5_030;
    let _ = computed(&ide, doc, window.clone());
    fill(&mut ide, doc);
    // Drawn after the mark, which records the checkpoints up to it.
    assert!(!computed(&ide, doc, window.clone()).is_empty());
    let before = ide.decoration_caches()[0].2;
    assert!(before > 5_000 / CHECKPOINT_LINES);
    // Open a bracket on line 300: every depth after it changes.
    let offset = ide.document(doc).unwrap().text.line_to_char(300);
    ide.set_selection(doc, Selection::caret(offset));
    ide.edit(doc, EditCommand::Insert("(".into()));
    let kept = ide.decoration_caches()[0].2;
    assert_eq!(kept, 300 / CHECKPOINT_LINES + 1);
    let text = ide.document(doc).unwrap().text.text();
    // Near the edit: resumed from a kept checkpoint and exact.
    assert_eq!(computed(&ide, doc, 300..340), reference(&text, 300..340, 0));
    // Far: omitted, then exact once filled again.
    let got = computed(&ide, doc, window.clone());
    assert!(got.is_empty(), "never the stale depth");
    fill(&mut ide, doc);
    assert_eq!(
        computed(&ide, doc, window.clone()),
        reference(&text, window, 0)
    );
}

#[test]
fn a_state_setting_drops_the_caches_and_others_do_not() {
    let f = fixture(400, "");
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.work.join("big.rs")).unwrap();
    let text = source(400);
    assert_eq!(computed(&ide, doc, 300..320), reference(&text, 300..320, 0));
    assert_eq!(ide.decoration_caches().len(), 1);
    ide.set_extension_setting(
        "sorite.depth",
        "label",
        SettingLayer::User,
        SettingData::Text("x".into()),
    )
    .unwrap();
    assert_eq!(ide.decoration_caches().len(), 1, "output-only setting");
    ide.set_extension_setting(
        "sorite.depth",
        "start",
        SettingLayer::User,
        SettingData::Integer(2),
    )
    .unwrap();
    assert!(ide.decoration_caches().is_empty(), "state setting");
    assert_eq!(computed(&ide, doc, 300..320), reference(&text, 300..320, 2));
}

#[test]
fn too_deep_nesting_is_left_out_from_where_it_stops() {
    let dir = fixture(1, "");
    let mut text = String::from("fn f() {}\n");
    text.push_str(&"(".repeat(usize::from(LIMIT) + 5));
    text.push_str("\n(a)\n");
    fs::write(dir.work.join("deep.rs"), &text).unwrap();
    let mut ide = ide(&dir);
    let doc = ide.open_file(&dir.work.join("deep.rs")).unwrap();
    let got = computed(&ide, doc, 0..3);
    // Line 0 has no brackets... it has `()`: those are drawn; nothing from
    // the unresolved line on.
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|(at, _)| *at < 10));
    ide.poll(Instant::now());
    assert!(computed(&ide, doc, 2..3).is_empty());
}

#[test]
fn every_bundled_theme_defines_the_nesting_roles_and_overrides_win() {
    let f = fixture(1, "");
    let mut ide = ide(&f);
    let roles: Vec<String> = ide_contracts::colour_roles::ROLE_SEQUENCES
        .iter()
        .flat_map(|s| s.roles().collect::<Vec<_>>())
        .collect();
    assert_eq!(roles.len(), 12);
    let themes: Vec<String> = ide.themes().iter().map(|t| t.id.clone()).collect();
    assert!(themes.len() >= 4, "{themes:?}");
    for theme in ide.themes() {
        for role in &roles {
            assert!(
                theme.editor.roles.contains_key(role),
                "{} lacks {role}",
                theme.id
            );
        }
    }
    let theme_colour = ide.theme().editor.roles["editor.bracketNesting.2"];
    assert_eq!(
        ide.colour_role("editor.bracketNesting.2"),
        Some(theme_colour)
    );
    let mut appearance = ide.settings().appearance.clone();
    appearance
        .overrides
        .colours
        .insert("editor.bracketNesting.2".into(), "#010203".into());
    ide.set_appearance(appearance).unwrap();
    assert_eq!(
        ide.colour_role("editor.bracketNesting.2"),
        ide_core::theme::Rgba::parse("#010203")
    );
    assert_eq!(ide.colour_role("safety.trust"), None);
    assert_eq!(ide.colour_role("editor.bracketNesting.7"), None);
}
