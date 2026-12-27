//! Git files and EditorConfig in the core: which paths an ignore or
//! attributes pattern matches (with the same matcher Sorite's exclusions
//! use), attribute and property documentation on hover, completion of
//! paths, attribute names and EditorConfig properties, and `.gitmodules`
//! entries. Nothing here writes a file.

use std::path::{Path, PathBuf};

use ide_languages::lsp::lsp_types::CompletionItemKind;
use ide_languages::structured::Format;
use ide_languages::structured::lines::LineFormat;

use super::Ide;
use super::supporting::StructuredCompletion;
use crate::documents::DocumentId;

/// Most paths listed for a pattern.
pub const MAX_PATTERN_MATCHES: usize = 200;
/// Most file system entries visited to find them.
const MAX_PATTERN_VISITS: usize = 20_000;
/// Most names proposed for a path.
const MAX_PATH_PROPOSALS: usize = 500;

/// Paths a pattern line matches, relative to the file's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternMatches {
    pub pattern: String,
    /// The folder the pattern is relative to.
    pub base: PathBuf,
    /// Matched files and folders (a matched folder stands for its
    /// contents, which are not listed).
    pub paths: Vec<PathBuf>,
    /// `!pattern`: matched paths are re-included.
    pub negated: bool,
    /// The bounds stopped the search early.
    pub truncated: bool,
}

/// `.gitattributes` attributes Sorite documents.
const ATTRIBUTES: &[(&str, &str)] = &[
    (
        "text",
        "Normalise line endings to LF in the repository (`text=auto` lets Git decide; `-text` never converts).",
    ),
    (
        "eol",
        "Line ending in the working tree: `eol=lf` or `eol=crlf` (implies `text`).",
    ),
    ("crlf", "Deprecated alias of `text` / `eol`."),
    ("binary", "Macro for `-diff -merge -text`: treat as binary."),
    (
        "diff",
        "How Git diffs the file: `-diff` treats it as binary; `diff=<driver>` uses a configured driver.",
    ),
    (
        "merge",
        "Merge strategy: `-merge` keeps the current version on conflict; `merge=<driver>` uses a driver.",
    ),
    (
        "filter",
        "Clean/smudge filter driver, such as `filter=lfs` for Git LFS.",
    ),
    ("ident", "Expand `$Id$` to the blob name on checkout."),
    ("export-ignore", "Leave the path out of `git archive`."),
    (
        "export-subst",
        "Expand placeholders in the file during `git archive`.",
    ),
    (
        "delta",
        "`-delta`: do not delta-compress the file in packs.",
    ),
    ("encoding", "Encoding Git GUIs use to show the file."),
    (
        "working-tree-encoding",
        "Encoding of the file in the working tree (Git stores UTF-8).",
    ),
    (
        "whitespace",
        "Which whitespace problems `git diff --check` reports.",
    ),
    ("lockable", "Git LFS: the file is read-only until locked."),
    (
        "linguist-generated",
        "GitHub Linguist: generated file (hidden in diffs, left out of statistics).",
    ),
    (
        "linguist-vendored",
        "GitHub Linguist: vendored code (left out of statistics).",
    ),
    (
        "linguist-documentation",
        "GitHub Linguist: documentation (left out of statistics).",
    ),
    (
        "linguist-language",
        "GitHub Linguist: override the detected language.",
    ),
    (
        "linguist-detectable",
        "GitHub Linguist: count the file in language statistics.",
    ),
];

/// EditorConfig properties, their documentation and accepted values.
const EDITORCONFIG: &[(&str, &str, &[&str])] = &[
    (
        "root",
        "Stop looking for `.editorconfig` files in parent folders (top of the file only).",
        &["true"],
    ),
    (
        "indent_style",
        "Indent with tabs or spaces.",
        &["space", "tab"],
    ),
    (
        "indent_size",
        "Columns per indentation level, or `tab` to use `tab_width`.",
        &["2", "4", "8", "tab"],
    ),
    (
        "tab_width",
        "Columns a tab character takes (defaults to `indent_size`).",
        &["2", "4", "8"],
    ),
    (
        "end_of_line",
        "Line endings written on save.",
        &["lf", "crlf", "cr"],
    ),
    (
        "charset",
        "File encoding. Sorite reads and writes UTF-8 (with or without BOM) only.",
        &["utf-8", "utf-8-bom", "latin1", "utf-16be", "utf-16le"],
    ),
    (
        "trim_trailing_whitespace",
        "Remove whitespace at the end of lines when saving.",
        &["true", "false"],
    ),
    (
        "insert_final_newline",
        "End the file with a line break when saving.",
        &["true", "false"],
    ),
    (
        "max_line_length",
        "Preferred line length (Sorite shows it but never wraps text).",
        &["80", "100", "120", "off"],
    ),
];

/// `.gitmodules` keys.
const SUBMODULE_KEYS: &[(&str, &str)] = &[
    (
        "path",
        "Folder of the submodule, relative to the repository root.",
    ),
    ("url", "Where the submodule is cloned from."),
    ("branch", "Branch `git submodule update --remote` follows."),
    (
        "update",
        "How `git submodule update` updates it: checkout, rebase, merge or none.",
    ),
    (
        "ignore",
        "Which changes `git status` reports: all, dirty, untracked or none.",
    ),
    ("shallow", "Clone with a history depth of 1."),
    (
        "fetchRecurseSubmodules",
        "Fetch the submodule's own submodules.",
    ),
];

fn completion(label: &str, kind: CompletionItemKind, doc: Option<&str>) -> StructuredCompletion {
    StructuredCompletion {
        label: label.to_owned(),
        insert: label.to_owned(),
        kind,
        detail: None,
        documentation: doc.map(str::to_owned),
        deprecated: false,
    }
}

impl Ide {
    fn line_format(&self, id: DocumentId) -> Option<LineFormat> {
        match self.documents.get(&id)?.structured.as_ref()?.format {
            Format::Lines(f) => Some(f),
            _ => None,
        }
    }

    /// The text of zero-based `line` without its line break.
    fn line_text(&self, id: DocumentId, line: usize) -> Option<String> {
        let doc = self.documents.get(&id)?;
        let text = doc.text.line(line)?.to_string();
        Some(text.trim_end_matches(['\n', '\r']).to_owned())
    }

    /// The paths an ignore or attributes pattern on `line` matches, found
    /// with the Git ignore matcher below the file's folder (inside its
    /// workspace folder, bounded). `None` for other lines and files.
    pub fn pattern_matches(&self, id: DocumentId, line: usize) -> Option<PatternMatches> {
        let format = self.line_format(id)?;
        if !matches!(format, LineFormat::Ignore | LineFormat::Attributes) {
            return None;
        }
        let text = self.line_text(id, line)?;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return None;
        }
        let pattern = match format {
            LineFormat::Attributes => trimmed
                .split_whitespace()
                .next()
                .unwrap_or(trimmed)
                .trim_matches('"')
                .to_owned(),
            _ => trimmed.to_owned(),
        };
        let doc = self.documents.get(&id)?;
        let root = self.owner_root(&doc.path)?.root().to_path_buf();
        let base = doc.path.parent()?.to_path_buf();
        if !base.starts_with(&root) {
            return None;
        }
        let mut builder = ignore::gitignore::GitignoreBuilder::new(&base);
        builder.add_line(None, &pattern).ok()?;
        let matcher = builder.build().ok()?;
        let negated = pattern.starts_with('!');
        let mut out = PatternMatches {
            pattern,
            base: base.clone(),
            paths: Vec::new(),
            negated,
            truncated: false,
        };
        let mut visited = 0usize;
        let mut stack = vec![base.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                visited += 1;
                if visited > MAX_PATTERN_VISITS || out.paths.len() >= MAX_PATTERN_MATCHES {
                    out.truncated = true;
                    return Some(out);
                }
                let path = entry.path();
                if entry.file_name() == ".git" {
                    continue;
                }
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                let m = matcher.matched(&path, is_dir);
                if m.is_ignore() || m.is_whitelist() {
                    out.paths
                        .push(path.strip_prefix(&base).unwrap_or(&path).to_path_buf());
                } else if is_dir && !entry.file_type().is_ok_and(|t| t.is_symlink()) {
                    stack.push(path);
                }
            }
        }
        out.paths.sort();
        Some(out)
    }

    /// Hover text for line formats: pattern matches, attribute and
    /// property documentation, submodule paths.
    pub(crate) fn line_hover(&self, id: DocumentId, offset: usize) -> Option<String> {
        let format = self.line_format(id)?;
        let doc = self.documents.get(&id)?;
        let line = doc.text.char_to_line(offset.min(doc.text.len_chars()));
        let column = offset - doc.text.line_to_char(line);
        let text = self.line_text(id, line)?;
        let word = word_at(&text, column);
        match format {
            LineFormat::Ignore => self.pattern_hover(id, line),
            LineFormat::Attributes => {
                let pattern_end = text
                    .trim_start()
                    .find(char::is_whitespace)
                    .map(|e| e + (text.len() - text.trim_start().len()));
                if pattern_end.is_some_and(|e| column > e) {
                    let name = word.trim_start_matches(['-', '!']).split('=').next()?;
                    let (_, docs) = ATTRIBUTES.iter().find(|(n, _)| *n == name)?;
                    return Some(format!("**{name}**\n\n{docs}"));
                }
                self.pattern_hover(id, line)
            }
            LineFormat::EditorConfig => {
                let key = text.split(['=', ':']).next()?.trim();
                let (name, docs, values) = EDITORCONFIG.iter().find(|(n, _, _)| *n == key)?;
                Some(format!(
                    "**{name}**\n\n{docs}\n\nValues: {}",
                    values.join(", ")
                ))
            }
            LineFormat::GitConfig => {
                let (key, value) = text
                    .split_once('=')
                    .map_or((text.trim(), ""), |(k, v)| (k.trim(), v.trim()));
                let (name, docs) = SUBMODULE_KEYS.iter().find(|(n, _)| *n == key)?;
                let mut out = format!("**{name}**\n\n{docs}");
                if *name == "path" && !value.is_empty() {
                    let folder = doc.path.parent()?.join(value);
                    out.push_str(if folder.is_dir() {
                        "\n\nThe folder exists."
                    } else {
                        "\n\nThe folder does not exist yet (run `git submodule update --init`)."
                    });
                }
                Some(out)
            }
            LineFormat::YarnLock | LineFormat::GradleLock => None,
        }
    }

    fn pattern_hover(&self, id: DocumentId, line: usize) -> Option<String> {
        let m = self.pattern_matches(id, line)?;
        let mut out = format!("**Pattern** `{}`", m.pattern);
        if m.negated {
            out.push_str("\n\nRe-includes paths an earlier pattern excluded.");
        }
        if m.paths.is_empty() {
            out.push_str("\n\nMatches nothing in this folder now.");
            return Some(out);
        }
        out.push_str(&format!(
            "\n\nMatches {}{} path{} (a folder stands for its contents):\n",
            m.paths.len(),
            if m.truncated { "+" } else { "" },
            if m.paths.len() == 1 { "" } else { "s" }
        ));
        for p in m.paths.iter().take(10) {
            out.push_str(&format!("\n- `{}`", p.display()));
        }
        if m.paths.len() > 10 {
            out.push_str(&format!(
                "\n- … and {} more (Go to Definition lists them)",
                m.paths.len() - 10
            ));
        }
        Some(out)
    }

    /// The paths a pattern line matches, as a location list (Go to
    /// Definition on an ignore or attributes line). `None` for other lines.
    pub(crate) fn pattern_locations(
        &self,
        id: DocumentId,
    ) -> Option<crate::semantics::LocationList> {
        let doc = self.documents.get(&id)?;
        let line = doc
            .text
            .char_to_line(doc.selection.head.min(doc.text.len_chars()));
        let m = self.pattern_matches(id, line)?;
        Some(crate::semantics::LocationList {
            title: format!(
                "{}{} paths match `{}`",
                m.paths.len(),
                if m.truncated { "+" } else { "" },
                m.pattern
            ),
            references: true,
            // Folders are listed on hover; only files can be opened.
            items: m
                .paths
                .iter()
                .filter(|p| m.base.join(p).is_file())
                .map(|p| crate::semantics::LocationItem {
                    path: m.base.join(p),
                    position: ide_text::Utf16Position {
                        line: 0,
                        character: 0,
                    },
                    preview: Some(p.display().to_string()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        })
    }

    /// Proposals at the caret of a line format, with the chars typed.
    pub(crate) fn line_completions(
        &self,
        id: DocumentId,
        caret: usize,
    ) -> Option<(usize, bool, Vec<StructuredCompletion>)> {
        let format = self.line_format(id)?;
        let doc = self.documents.get(&id)?;
        let line = doc.text.char_to_line(caret);
        let before = doc.text.slice_to_string(doc.text.line_to_char(line)..caret);
        let trimmed = before.trim_start();
        if trimmed.starts_with(['#', ';']) {
            return None;
        }
        match format {
            LineFormat::Ignore => self.path_completions(&doc.path, trimmed.trim_start_matches('!')),
            LineFormat::Attributes => match trimmed.rfind(char::is_whitespace) {
                Some(space) => {
                    let typed = trimmed[space + 1..].trim_start_matches(['-', '!']);
                    let items = ATTRIBUTES
                        .iter()
                        .map(|(n, d)| completion(n, CompletionItemKind::PROPERTY, Some(d)))
                        .collect();
                    Some((typed.chars().count(), false, items))
                }
                None => self.path_completions(&doc.path, trimmed),
            },
            LineFormat::EditorConfig => {
                if trimmed.starts_with('[') {
                    return None;
                }
                match trimmed.find(['=', ':']) {
                    None => {
                        let items = EDITORCONFIG
                            .iter()
                            .map(|(n, d, _)| {
                                let mut c = completion(n, CompletionItemKind::PROPERTY, Some(d));
                                c.insert = format!("{n} = ");
                                c
                            })
                            .collect();
                        Some((trimmed.chars().count(), false, items))
                    }
                    Some(eq) => {
                        let key = trimmed[..eq].trim();
                        let (_, _, values) = EDITORCONFIG.iter().find(|(n, _, _)| *n == key)?;
                        let typed = trimmed[eq + 1..].trim_start();
                        let items = values
                            .iter()
                            .map(|v| completion(v, CompletionItemKind::VALUE, None))
                            .collect();
                        Some((typed.chars().count(), false, items))
                    }
                }
            }
            LineFormat::GitConfig if !trimmed.contains('=') && !trimmed.starts_with('[') => {
                let items = SUBMODULE_KEYS
                    .iter()
                    .map(|(n, d)| {
                        let mut c = completion(n, CompletionItemKind::PROPERTY, Some(d));
                        c.insert = format!("{n} = ");
                        c
                    })
                    .collect();
                Some((trimmed.chars().count(), false, items))
            }
            _ => None,
        }
    }

    /// Files and folders next to `file` for a typed path (inside its
    /// workspace folder, bounded). A leading `/` is the file's folder,
    /// as in ignore files.
    fn path_completions(
        &self,
        file: &Path,
        typed_path: &str,
    ) -> Option<(usize, bool, Vec<StructuredCompletion>)> {
        let root = self.owner_root(file)?.root().to_path_buf();
        let base = file.parent()?;
        let rel = typed_path.trim_start_matches('/');
        let (folder, typed) = rel.rsplit_once('/').map_or(("", rel), |(f, t)| (f, t));
        if folder.contains("..") || folder.contains(['*', '?', '[', '\\']) {
            return None;
        }
        let dir = base.join(folder);
        if !dir.starts_with(&root) {
            return None;
        }
        let mut items = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .take(MAX_PATH_PROPOSALS)
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            let mut c = completion(
                &name,
                if is_dir {
                    CompletionItemKind::FOLDER
                } else {
                    CompletionItemKind::FILE
                },
                None,
            );
            if is_dir {
                c.insert = format!("{name}/");
            }
            items.push(c);
        }
        items.sort_by(|a, b| a.label.cmp(&b.label));
        Some((typed.chars().count(), false, items))
    }
}

/// The whitespace-separated word around `column` (chars).
fn word_at(line: &str, column: usize) -> &str {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let at = column.min(chars.len());
    let start = chars[..at]
        .iter()
        .rposition(|(_, c)| c.is_whitespace())
        .map_or(0, |i| chars[i].0 + chars[i].1.len_utf8());
    let end = chars[at..]
        .iter()
        .find(|(_, c)| c.is_whitespace())
        .map_or(line.len(), |(b, _)| *b);
    &line[start.min(end)..end]
}

impl Ide {
    /// The EditorConfig properties of a document (cached; untitled
    /// documents have none).
    pub fn editorconfig_of(
        &self,
        id: DocumentId,
    ) -> std::sync::Arc<crate::editorconfig::EditorConfig> {
        let mut cache = self.editorconfigs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = cache.get(&id) {
            return std::sync::Arc::clone(found);
        }
        let config = match self.documents.get(&id) {
            Some(doc) if !doc.untitled => crate::editorconfig::resolve(&doc.path),
            _ => crate::editorconfig::EditorConfig::default(),
        };
        let config = std::sync::Arc::new(config);
        if self.documents.contains_key(&id) {
            cache.insert(id, std::sync::Arc::clone(&config));
        }
        config
    }

    /// What one indentation level inserts in a document: EditorConfig,
    /// else the language's settings.
    pub fn indent_unit_of(&self, id: DocumentId) -> ide_text::IndentUnit {
        match self.formatting_of(id) {
            Ok(f) if f.insert_spaces => {
                ide_text::IndentUnit::Spaces(u8::try_from(f.tab_size.clamp(1, 16)).unwrap_or(4))
            }
            Ok(_) => ide_text::IndentUnit::Tab,
            Err(_) => ide_text::IndentUnit::default(),
        }
    }

    /// Apply EditorConfig before a save: trailing whitespace and final
    /// newline as one undoable edit, and the line ending the bytes are
    /// written with. Reads the configuration afresh.
    pub(crate) fn apply_editorconfig_before_save(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.untitled {
            return;
        }
        let config = std::sync::Arc::new(crate::editorconfig::resolve(&doc.path));
        let is_editorconfig = doc.path.file_name().is_some_and(|n| n == ".editorconfig");
        {
            let mut cache = self.editorconfigs.lock().unwrap_or_else(|e| e.into_inner());
            if is_editorconfig {
                // Every open document may be affected.
                cache.clear();
            }
            cache.insert(id, std::sync::Arc::clone(&config));
        }
        let edits = crate::editorconfig::save_edits(&config, &doc.text.text());
        if !edits.is_empty()
            && let Err(err) = self.replace_ranges(id, edits, "EditorConfig")
        {
            self.notices.push(crate::Notice::Warning(format!(
                "EditorConfig was not applied: {err}"
            )));
        }
        if let Some(eol) = config.end_of_line
            && let Some(doc) = self.documents.get_mut(&id)
        {
            let wanted = match eol {
                crate::editorconfig::EndOfLine::Lf => ide_text::LineEnding::Lf,
                crate::editorconfig::EndOfLine::Crlf => ide_text::LineEnding::Crlf,
            };
            if doc.text.line_ending() != wanted {
                doc.text.set_line_ending(wanted);
            }
        }
    }

    /// Change the line endings `id` is saved with (the status bar's line
    /// ending item, Phase 3 035). The text in memory does not change; the
    /// document becomes unsaved until it is saved with the new endings.
    pub fn set_document_line_ending(
        &mut self,
        id: DocumentId,
        ending: ide_text::LineEnding,
    ) -> Result<(), String> {
        let doc = self.documents.get_mut(&id).ok_or("no such document")?;
        if doc.text.line_ending() == ending {
            return Ok(());
        }
        doc.text.set_line_ending(ending);
        let revision = doc.text.revision().0;
        self.mark(crate::invalidations::Invalidation::Document {
            doc: ide_contracts::DocumentId(id.0),
            revision,
        });
        Ok(())
    }

    /// Forget a closed document's EditorConfig.
    pub(crate) fn forget_editorconfig(&self, id: DocumentId) {
        self.editorconfigs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }
}

impl Ide {
    /// The YAML anchor an alias at the caret names: its node, and every
    /// alias of it (for references). `None` elsewhere.
    fn yaml_anchor_at(&self, id: DocumentId) -> Option<(usize, Vec<usize>)> {
        let (format, analysis) = self.structured_analysis(id)?;
        if format != Format::Yaml {
            return None;
        }
        let doc = self.documents.get(&id)?;
        let caret = doc.selection.head;
        let mut node = analysis.node_at(caret)?;
        // At the start of an anchored collection the caret is also at the
        // start of its first child: prefer the anchored ancestor (where Go
        // to Definition leaves the caret).
        while analysis.nodes[node].anchor.is_none() && analysis.nodes[node].alias.is_none() {
            match analysis.nodes[node].parent {
                Some(p) if analysis.nodes[p].range.start == caret => node = p,
                _ => break,
            }
        }
        let n = &analysis.nodes[node];
        let (name, anchor) = match (&n.alias, &n.anchor) {
            (Some(alias), _) => (alias.clone(), analysis.anchor(alias, n.range.start)?),
            (None, Some(anchor)) => (anchor.clone(), node),
            _ => return None,
        };
        let aliases = analysis
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, x)| x.alias.as_deref() == Some(name.as_str()))
            .filter(|(_, x)| analysis.anchor(&name, x.range.start) == Some(anchor))
            .map(|(i, _)| i)
            .collect();
        Some((anchor, aliases))
    }

    /// Go to Definition in a structured file: a YAML alias goes to its
    /// anchor, a value an extension describes to what it names. Returns `false` when there is nothing to do here.
    pub(crate) fn structured_definition(&mut self, id: DocumentId) -> bool {
        let Some((_, analysis)) = self.structured_analysis(id) else {
            return false;
        };
        let Some((anchor, _)) = self.yaml_anchor_at(id) else {
            let analysis = std::sync::Arc::clone(analysis);
            return self.reference_definition(id, &analysis);
        };
        let at = analysis.nodes[anchor].range.start;
        self.go_to_char(id, at);
        true
    }

    /// Put the caret at `at` and show it.
    pub(crate) fn go_to_char(&mut self, id: DocumentId, at: usize) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.selection = ide_text::Selection::caret(at.min(doc.text.len_chars()));
        }
        self.pending_events.push(crate::IdeEvent::Navigate(id));
        (self.waker)();
    }

    /// A list of the places in one document that use a name: where it is
    /// defined first.
    pub(crate) fn locations_in(
        &self,
        id: DocumentId,
        title: &str,
        definition: std::ops::Range<usize>,
        uses: &[std::ops::Range<usize>],
    ) -> crate::semantics::LocationList {
        let doc = &self.documents[&id];
        let items = std::iter::once(&definition)
            .chain(uses)
            .map(|range| {
                let position = doc
                    .text
                    .char_to_utf16(range.start.min(doc.text.len_chars()));
                crate::semantics::LocationItem {
                    path: doc.path.clone(),
                    position,
                    preview: doc
                        .text
                        .line(position.line as usize)
                        .map(|l| l.to_string().trim().chars().take(200).collect()),
                    ..Default::default()
                }
            })
            .collect();
        crate::semantics::LocationList {
            title: format!("{title}: {} uses", uses.len()),
            references: true,
            items,
            ..Default::default()
        }
    }

    /// References in a structured file: a YAML anchor and its aliases, or
    /// a key and the values that name it.
    pub(crate) fn structured_references(
        &self,
        id: DocumentId,
    ) -> Option<crate::semantics::LocationList> {
        let (_, analysis) = self.structured_analysis(id)?;
        let Some((anchor, aliases)) = self.yaml_anchor_at(id) else {
            return self.reference_uses(id, analysis);
        };
        let range = |node: usize| analysis.nodes[node].range.clone();
        let name = analysis.nodes[anchor].anchor.as_deref().unwrap_or_default();
        let uses: Vec<_> = aliases.into_iter().map(range).collect();
        Some(self.locations_in(id, &format!("&{name}"), range(anchor), &uses))
    }

    /// Format a JSON or JSONC document in the core (one undoable edit).
    /// `None` for other documents; refused while the text has errors.
    pub(crate) fn format_structured(&mut self, id: DocumentId) -> Option<Result<(), String>> {
        let (format, analysis) = self.structured_analysis(id)?;
        if !matches!(format, Format::Json | Format::Jsonc) {
            return None;
        }
        if analysis
            .problems
            .iter()
            .any(|p| p.severity == ide_languages::structured::Severity::Error)
        {
            return Some(Err("Fix the syntax errors before formatting".into()));
        }
        let unit = self.indent_unit_of(id).text();
        let doc = self.documents.get(&id)?;
        let text = doc.text.text();
        let formatted = ide_languages::structured::format::format_json(&text, &unit);
        if formatted == text {
            self.notices
                .push(crate::Notice::Info("Already formatted".into()));
            return Some(Ok(()));
        }
        let all = 0..doc.text.len_chars();
        Some(self.replace_ranges(id, vec![(all, formatted)], "Format Document"))
    }
}
