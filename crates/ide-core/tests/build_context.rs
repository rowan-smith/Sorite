//! Build awareness through the core (P4-022): code the server reports as
//! unnecessary or not compiled is faded, server-specific requests (macro
//! expansion, header and source switching, includes) are offered only by
//! the servers that answer them, and a project's selected configuration
//! reaches its own language server and no other.
//! Uses the deterministic fake server.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::commands::ids;
use ide_core::config::ConfigPaths;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::semantics::ContextState;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeEvent, IdeOptions, SemanticStatus};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

/// A workspace whose `languages` are served by the fake server with `args`.
fn fixture(languages: &[&str], args: &[&str], files: &[(&str, &str)]) -> Fixture {
    fixture_as("fake", languages, args, files)
}

/// [`fixture`] with the server known by `id`.
fn fixture_as(id: &str, languages: &[&str], args: &[&str], files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("config")).unwrap();
    // Canonical: the fake server echoes the URIs it is given (macOS
    // temporary folders are behind a link).
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("project");
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.server_overrides = languages
        .iter()
        .map(|language| {
            (
                LanguageId::new(language),
                Some(ServerConfig {
                    id: id.into(),
                    command: fake_server(),
                    args: args.iter().map(|a| (*a).to_owned()).collect(),
                    settings: None,
                    inherit_env: Vec::new(),
                    runtimes: Vec::new(),
                    runtime_gap: None,
                    env: Vec::new(),
                    initialization_options: None,
                    approved: None,
                    client_commands: Vec::new(),
                    startup: None,
                    save_check: None,
                    readiness: ide_core::languages::lsp::ServerReadiness::Running,
                }),
            )
        })
        .collect();
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn poll_until(
    ide: &mut Ide,
    what: &str,
    mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool,
) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while Instant::now() < deadline {
        let events = ide.poll(Instant::now());
        all.extend(events.iter().cloned());
        if done(ide, &events) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    panic!("timed out waiting for {what}; events: {all:?}");
}

fn running(ide: &Ide, id: DocumentId) -> bool {
    matches!(
        ide.language_status(id).semantic,
        SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        }
    )
}

/// Open `name` and wait until its server is running.
/// `root` and a `/`-separated relative path, with native separators (the
/// core compares paths component-wise only after canonicalising them).
fn native(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

fn open(f: &mut Fixture, name: &str) -> DocumentId {
    let id = f.ide.open_file(&native(&f.root, name)).unwrap();
    poll_until(&mut f.ide, "the server", |ide, _| running(ide, id));
    id
}

fn faded(ide: &Ide, id: DocumentId) -> Vec<String> {
    let doc = ide.document(id).unwrap();
    let text: Vec<char> = doc.text.text().chars().collect();
    ide.decorations(id, 0..doc.text.len_lines())
        .into_iter()
        .filter(|d| d.kind == DecorationKind::Inactive)
        .map(|d| text[d.range].iter().collect())
        .collect()
}

#[test]
fn unnecessary_and_inactive_code_is_faded_and_follows_edits() {
    let source = "fn main() {\n    let UNUSED = 1;\n}\n// INACTIVE branch\n";
    let mut f = fixture(&["rust"], &[], &[("src/main.rs", source)]);
    let id = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "faded code", |ide, _| faded(ide, id).len() == 2);
    let mut shown = faded(&f.ide, id);
    shown.sort();
    assert_eq!(shown, ["// INACTIVE branch", "UNUSED"]);
    // The unnecessary hint is faded, not underlined as well.
    let doc = f.ide.document(id).unwrap();
    let underlined = f
        .ide
        .decorations(id, 0..doc.text.len_lines())
        .into_iter()
        .filter(|d| matches!(d.kind, DecorationKind::Underline(_)))
        .count();
    assert_eq!(underlined, 0);
    // Typing above moves the regions with the text until the server
    // answers for the new version.
    f.ide.set_selection(id, Selection::caret(0));
    f.ide.edit(id, EditCommand::Type("// x\n".into()));
    let mut shown = faded(&f.ide, id);
    shown.sort();
    assert_eq!(shown, ["// INACTIVE branch", "UNUSED"]);
    poll_until(&mut f.ide, "the new version's regions", |ide, _| {
        let doc = ide.document(id).unwrap();
        doc.inactive.len() == 1 && doc.text.text().starts_with("// x")
    });
    assert_eq!(faded(&f.ide, id).len(), 2);
}

#[test]
fn macro_expansion_is_offered_only_by_a_server_that_expands_macros() {
    let source = "fn main() {\n    println!(\"hi\");\n}\n";
    let mut f = fixture(
        &["rust"],
        &["--server-name", "rust-analyzer"],
        &[("src/main.rs", source)],
    );
    let id = open(&mut f, "src/main.rs");
    assert!(f.ide.server_extension_available(id, ids::EXPAND_MACRO));
    assert!(
        !f.ide
            .server_extension_available(id, ids::SWITCH_SOURCE_HEADER)
    );
    assert!(!f.ide.server_extension_available(id, ids::SHOW_INCLUDES));
    let at = source.find("println").unwrap() + 2;
    f.ide.set_selection(id, Selection::caret(at));
    f.ide.expand_macro(id).unwrap();
    poll_until(&mut f.ide, "the expansion", |ide, _| ide.hover().is_some());
    let hover = f.ide.hover().unwrap();
    assert!(
        hover.text.contains("Expansion of `println!`"),
        "{}",
        hover.text
    );
    assert!(hover.text.contains("expanded(println)"), "{}", hover.text);
    // The same answer in a tab, when a person wants to read it there
    // (P4E-057).
    use ide_core::artifacts::{ArtifactView, DocumentView};
    use ide_core::generated_code::EXTENSION;
    assert!(f.ide.show_expansion(id).is_err(), "it is off");
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    for _ in 0..2 {
        f.ide.show_expansion(id).unwrap();
        let mut opened = None;
        poll_until(&mut f.ide, "the tab", |ide, _| {
            opened = opened.or(ide.take_opened_generated());
            opened.is_some()
        });
        let all = f.ide.artifacts();
        assert_eq!(all.len(), 1, "one for the same call");
        assert_eq!(Some(all[0].id), opened);
        assert_eq!(all[0].name, "println! (main.rs:2)");
        assert!(matches!(all[0].view, ArtifactView::Ready(_)));
        let Some(DocumentView::Ready(text)) = all[0].document("listing") else {
            panic!("no text");
        };
        assert_eq!(text.text, "expanded(println)");
        assert!(text.unmapped.is_some(), "no origin is invented");
    }
    // A plain server is never asked.
    let mut plain = fixture(&["rust"], &[], &[("src/main.rs", source)]);
    let id = open(&mut plain, "src/main.rs");
    assert!(!plain.ide.server_extension_available(id, ids::EXPAND_MACRO));
    let refused = plain.ide.expand_macro(id).unwrap_err();
    assert!(
        refused.contains("does not support macro expansion"),
        "{refused}"
    );
}

#[test]
fn header_and_source_switch_and_includes_come_from_clangd() {
    let files = [
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.20)\nproject(app CXX)\nadd_executable(app src/main.cpp)\n",
        ),
        (
            "src/main.cpp",
            "#include \"main.h\"\n#include \"util.h\"\nint main() {}\n",
        ),
        ("src/main.h", "#pragma once\n"),
        ("src/util.h", "#pragma once\n"),
    ];
    let mut f = fixture(
        &["c", "cpp"],
        &["--server-name", "clangd", "--document-links"],
        &files,
    );
    let main = open(&mut f, "src/main.cpp");
    assert!(
        f.ide
            .server_extension_available(main, ids::SWITCH_SOURCE_HEADER)
    );
    assert!(f.ide.server_extension_available(main, ids::SHOW_INCLUDES));
    assert!(!f.ide.server_extension_available(main, ids::EXPAND_MACRO));
    f.ide.show_includes(main).unwrap();
    poll_until(&mut f.ide, "the includes", |ide, _| {
        ide.locations().is_some()
    });
    let list = f.ide.locations().unwrap();
    let mut names: Vec<String> = list
        .items
        .iter()
        .map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["main.h", "util.h"], "{list:?}");
    f.ide.switch_source_header(main).unwrap();
    let header = native(&f.root, "src/main.h");
    poll_until(&mut f.ide, "the header", |ide, events| {
        events.iter().any(|e| {
            matches!(e, IdeEvent::Navigate(id)
                if ide.document(*id).is_some_and(|d| d.path == header))
        })
    });
}

fn cmake(name: &str) -> String {
    format!(
        "cmake_minimum_required(VERSION 3.20)\nproject({name} CXX)\nadd_executable({name} main.cpp)\n"
    )
}

fn pid(ide: &Ide, root: &Path) -> Option<u32> {
    ide.service_statuses()
        .into_iter()
        .find(|s| s.key.root == root)
        .and_then(|s| s.pid)
}

#[test]
fn a_selected_configuration_restarts_only_its_own_projects_server() {
    let (a, b) = (cmake("a"), cmake("b"));
    let files = [
        ("a/CMakeLists.txt", a.as_str()),
        ("a/main.cpp", "int main() {}\n"),
        ("b/CMakeLists.txt", b.as_str()),
        ("b/main.cpp", "int main() {}\n"),
        ("a/build-release/compile_commands.json", "[]"),
    ];
    let mut f = fixture(&["c", "cpp"], &[], &files);
    let a_main = open(&mut f, "a/main.cpp");
    let b_main = open(&mut f, "b/main.cpp");
    let (a_root, b_root) = (f.root.join("a"), f.root.join("b"));
    let project = |ide: &Ide, path: &Path| ide.projects_of(path).remove(0);
    let a_id = project(&f.ide, &native(&f.root, "a/main.cpp"));
    let b_id = project(&f.ide, &native(&f.root, "b/main.cpp"));
    let (a_pid, b_pid) = (pid(&f.ide, &a_root).unwrap(), pid(&f.ide, &b_root).unwrap());
    assert!(f.ide.semantic_context(&a_id).applied);
    // The picker lists the server default and the declared configurations.
    let (listed, choices) = f
        .ide
        .build_context_choices(&native(&f.root, "a/main.cpp"))
        .unwrap();
    assert_eq!(listed, a_id);
    let values: Vec<Option<&str>> = choices.iter().map(|(_, v, _)| v.as_deref()).collect();
    assert_eq!(values, [None, Some("Debug"), Some("Release"), Some("ASan")]);
    assert!(choices[0].2, "the server default is current");

    // Release has a compile database: clangd is pointed at it and only
    // project a's server restarts.
    f.ide
        .set_project_setting(&a_id, "project.configuration", Some("Release"))
        .unwrap();
    assert!(f.ide.semantic_context(&a_id).applied);
    poll_until(&mut f.ide, "a restarted", |ide, _| {
        running(ide, a_main) && pid(ide, &a_root).is_some_and(|p| p != a_pid)
    });
    assert_eq!(pid(&f.ide, &b_root), Some(b_pid));
    assert!(running(&f.ide, b_main));
    assert!(f.ide.semantic_context(&b_id).applied);

    // ASan has none: the selection is not honoured, so results say so and
    // code changes depending on them refuse (P4-013).
    f.ide
        .set_project_setting(&b_id, "project.configuration", Some("ASan"))
        .unwrap();
    let context = f.ide.semantic_context(&b_id);
    assert!(!context.applied, "{context:?}");
    assert_eq!(context.states, [ContextState::Selected]);
    assert!(
        context
            .note("b")
            .unwrap()
            .contains("is not applied by its language server"),
        "{context:?}"
    );
    assert_eq!(pid(&f.ide, &b_root), Some(b_pid));

    // A compile database for ASan appears (a build wrote it): the launch
    // would now carry it, but the running server predates it, so it is
    // requested, not applied, and code changes still refuse.
    std::fs::create_dir_all(f.root.join("b/build-asan")).unwrap();
    std::fs::write(f.root.join("b/build-asan/compile_commands.json"), "[]").unwrap();
    let context = f.ide.semantic_context(&b_id);
    assert_eq!(context.states, [ContextState::Requested], "{context:?}");
    assert!(!context.applied);
    let note = context.note("b").unwrap();
    assert!(note.contains("has not restarted with it yet"), "{note}");
    assert!(
        f.ide
            .unapplied_contexts(&native(&f.root, "b/main.cpp"))
            .iter()
            .any(|n| n.contains("has not restarted")),
    );

    // Selected again, the server restarts with it: applied, which is
    // Sorite's launch and not the server's confirmation.
    f.ide
        .set_project_setting(&b_id, "project.configuration", None)
        .unwrap();
    f.ide
        .set_project_setting(&b_id, "project.configuration", Some("ASan"))
        .unwrap();
    let context = f.ide.semantic_context(&b_id);
    assert_eq!(context.states, [ContextState::Applied], "{context:?}");
    assert!(context.applied);
    assert_eq!(context.note("b"), None);
    let described = context.describe("b").unwrap();
    assert!(
        described.contains("configuration ASan applied when its language server started, not confirmed by the server"),
        "{described}"
    );
    let a = f.ide.semantic_context(&a_id);
    assert_eq!(a.states, [ContextState::Applied]);
}

/// rust-analyzer reports its own diagnostics (type errors, inactive code)
/// only when pulled; its pushed `cargo check` results are kept beside them.
#[test]
fn a_pulling_servers_diagnostics_are_pulled_and_merged_with_pushed_ones() {
    let source = "fn main() {\n    let UNUSED = ERROR;\n}\n";
    let mut f = fixture_as(
        "rust-analyzer",
        &["rust"],
        &["--pull-diagnostics"],
        &[("src/main.rs", source)],
    );
    let id = open(&mut f, "src/main.rs");
    let messages = |ide: &Ide| {
        let mut m: Vec<String> = ide
            .document(id)
            .unwrap()
            .diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect();
        m.sort();
        m
    };
    poll_until(&mut f.ide, "pulled and pushed diagnostics", |ide, _| {
        messages(ide) == ["fake error", "unused"]
    });
    assert_eq!(faded(&f.ide, id), ["UNUSED"]);
    // Editing pulls again: the hint goes, the pushed error stays.
    let at = source.find("UNUSED").unwrap();
    f.ide.set_selection(id, Selection::new(at, at + 6));
    f.ide.edit(id, EditCommand::Type("used".into()));
    poll_until(&mut f.ide, "the new pull", |ide, _| {
        messages(ide) == ["fake error"]
    });
    // A server that is not known to pull gets pushes only, as before.
    let mut plain = fixture(
        &["rust"],
        &["--pull-diagnostics"],
        &[("src/main.rs", source)],
    );
    let id = open(&mut plain, "src/main.rs");
    poll_until(&mut plain.ide, "pushed diagnostics", |ide, _| {
        !ide.document(id).unwrap().diagnostics.is_empty()
    });
    std::thread::sleep(Duration::from_millis(300));
    plain.ide.poll(Instant::now());
    let pushed: Vec<String> = plain
        .ide
        .document(id)
        .unwrap()
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(pushed, ["fake error"]);
}

/// A module or package is part of a project, not a way of building it: it
/// is not offered as a choice no server could follow (P4-037).
#[test]
fn modules_are_not_offered_as_build_variants() {
    let files = [
        (
            "pom.xml",
            "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>shop</artifactId><version>1</version><packaging>pom</packaging><modules><module>core</module><module>app</module></modules></project>",
        ),
        (
            "core/pom.xml",
            "<project><parent><groupId>g</groupId><artifactId>shop</artifactId><version>1</version></parent><artifactId>core</artifactId></project>",
        ),
        (
            "app/pom.xml",
            "<project><parent><groupId>g</groupId><artifactId>shop</artifactId><version>1</version></parent><artifactId>app</artifactId></project>",
        ),
        ("core/src/main/java/C.java", "class C {}\n"),
    ];
    let mut f = fixture(&["java"], &[], &files);
    open(&mut f, "core/src/main/java/C.java");
    let path = native(&f.root, "core/src/main/java/C.java");
    let project = f.ide.projects_of(&path).remove(0);
    let model = f.ide.project_model();
    assert!(model.project(&project).unwrap().facts().variants.len() > 1);
    assert_eq!(f.ide.build_context_choices(&path), None);
    // One chosen by an earlier version can still be taken back.
    f.ide
        .set_project_setting(&project, "project.variant", Some("core"))
        .unwrap();
    let (_, choices) = f.ide.build_context_choices(&path).unwrap();
    assert_eq!(choices, [("project.variant", None, false)]);
}
