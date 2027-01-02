//! The inspection registry and folder profiles (P4-016).
//!
//! Findings come from compilers, analysers and linters; the language
//! modules describe their families ([`InspectionFamily`]: kind of tool,
//! certainty, category, documentation). The registry lists every rule
//! seen in the current findings or named in the settings, by its stable
//! id `source/code`, with its family and the level that applies.
//!
//! Folder profiles (`.sorite/inspections.toml`) are read lazily, once per
//! folder, and read again when the watcher reports the file; nothing is
//! polled.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ide_languages::inspections::{Certainty, InspectionFamily, SourceKind, family_of};

use crate::Ide;
use crate::documents::DocumentId;
use crate::inspections::{Inspections, Level, WorkspaceInspections, rule_names};

/// Registry rows kept (the most frequent rules first).
pub const MAX_REGISTRY: usize = 2000;

/// What a folder's file held when last read.
#[derive(Debug, Clone)]
enum Folder {
    None,
    Read(Arc<WorkspaceInspections>),
    Invalid(String),
}

#[derive(Debug, Default)]
pub(crate) struct FolderProfiles {
    // Filled lazily from `&self` lookups; the owner thread is the only
    // user, so the lock is never contended.
    folders: Mutex<HashMap<PathBuf, Folder>>,
}

fn info_of(
    families: &[InspectionFamily],
    source: Option<&str>,
    code: Option<&str>,
    tool_docs: Option<&str>,
) -> InspectionInfo {
    let family = family_of(families, source, code);
    InspectionInfo {
        id: rule_names(source, code)
            .into_iter()
            .next()
            .unwrap_or_default(),
        source: source.map(str::to_owned),
        code: code.map(str::to_owned),
        kind: family.map(|f| f.kind),
        certainty: family.map(|f| f.certainty),
        category: family.map(|f| f.category.to_owned()),
        explanation: family.map(|f| f.explanation.to_owned()),
        // Only a web address the tool sent is used as a link.
        docs: tool_docs
            .filter(|d| d.starts_with("https://") || d.starts_with("http://"))
            .map(str::to_owned)
            .or_else(|| family.zip(code).and_then(|(f, c)| f.docs_for(c))),
        suppress_in_source: family.is_some_and(|f| f.suppress.is_some()),
    }
}

/// What Sorite knows about a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectionInfo {
    /// `source/code`, else the code or the source.
    pub id: String,
    pub source: Option<String>,
    pub code: Option<String>,
    /// From the language module's family; `None` when no module
    /// describes the source.
    pub kind: Option<SourceKind>,
    pub certainty: Option<Certainty>,
    pub category: Option<String>,
    pub explanation: Option<String>,
    /// Where the rule is documented: the tool's own link when it sent
    /// one, else the family's.
    pub docs: Option<String>,
    /// The tool defines an in-source suppression Sorite can write.
    pub suppress_in_source: bool,
}

/// A row of the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    pub info: InspectionInfo,
    /// Current findings of the rule (open and stored files).
    pub findings: usize,
    /// The level the settings give it in the folder of its first finding;
    /// `None`: the tool's own severity.
    pub level: Option<Level>,
}

impl Ide {
    fn folder_profile(&self, root: &Path) -> Folder {
        let mut folders = self
            .semantic
            .folder_profiles
            .folders
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        folders
            .entry(root.to_path_buf())
            .or_insert_with(|| match WorkspaceInspections::load(root) {
                Ok(Some(w)) => Folder::Read(Arc::new(w)),
                Ok(None) => Folder::None,
                Err(e) => {
                    log::warn!("inspection profile not used: {e}");
                    Folder::Invalid(e)
                }
            })
            .clone()
    }

    /// The inspection settings that apply to `path`: the user's, with
    /// its folder's `.sorite/inspections.toml` on top.
    pub fn inspections_for(&self, path: &Path) -> Inspections {
        let folder = self.owner_root(path).map(|r| self.folder_profile(r.root()));
        match folder {
            Some(Folder::Read(w)) => Inspections::layered(&self.settings.inspections, Some(&w)),
            _ => Inspections::new(&self.settings.inspections),
        }
    }

    /// The folder file's `[unused]` settings for `root` (P4-017).
    pub(crate) fn unused_settings(&self, root: &Path) -> crate::inspections::UnusedSettings {
        match self.folder_profile(root) {
            Folder::Read(w) => w.unused.clone(),
            _ => Default::default(),
        }
    }

    /// Why a folder's inspection file is not used, if it is not.
    pub fn inspection_file_issue(&self, root: &Path) -> Option<String> {
        match self.folder_profile(root) {
            Folder::Invalid(e) => Some(e),
            _ => None,
        }
    }

    /// The watcher saw these paths change: read folder files again.
    pub(crate) fn inspection_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let suffix = Path::new(crate::inspections::WORKSPACE_FILE);
        let folder = Path::new(".sorite");
        if rescan
            || paths
                .iter()
                .any(|p| p.ends_with(suffix) || p.ends_with(folder))
        {
            self.semantic
                .folder_profiles
                .folders
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.reapply_inspections();
        }
    }

    /// Every inspection family the language modules describe.
    pub fn inspection_families(&self) -> Vec<InspectionFamily> {
        let mut out: Vec<InspectionFamily> = Vec::new();
        for p in self.providers().iter() {
            for f in p.inspections() {
                if !out.contains(f) {
                    out.push(f.clone());
                }
            }
        }
        if self.accessibility_on() {
            out.extend(crate::accessibility::families());
        }
        if self.gherkin_on() {
            out.extend(crate::gherkin::families());
        }
        if self.localization_on() {
            out.extend(crate::localization::families());
        }
        out
    }

    /// What is known about the rule a finding names.
    pub fn inspection_info(
        &self,
        source: Option<&str>,
        code: Option<&str>,
        tool_docs: Option<&str>,
    ) -> InspectionInfo {
        info_of(&self.inspection_families(), source, code, tool_docs)
    }

    /// The registry: every rule in the current findings, and every rule
    /// the user's settings name, most findings first (at most
    /// [`MAX_REGISTRY`]).
    pub fn inspection_registry(&self) -> Vec<RegistryEntry> {
        let families = self.inspection_families();
        let mut rows: BTreeMap<String, (InspectionInfo, usize, Option<PathBuf>)> = BTreeMap::new();
        let mut add =
            |source: Option<&str>, code: Option<&str>, docs: Option<&str>, path: Option<&Path>| {
                let id = rule_names(source, code)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                if id.is_empty() {
                    return;
                }
                let row = rows.entry(id).or_insert_with(|| {
                    (
                        info_of(&families, source, code, docs),
                        0,
                        path.map(Path::to_path_buf),
                    )
                });
                if path.is_some() {
                    row.1 += 1;
                    if row.2.is_none() {
                        row.2 = path.map(Path::to_path_buf);
                    }
                }
            };
        for file in self.problems() {
            for p in &file.problems {
                add(
                    p.source.as_deref(),
                    p.code.as_deref(),
                    None,
                    Some(&file.path),
                );
            }
        }
        let settings = &self.settings.inspections;
        for rule in settings
            .rules
            .keys()
            .chain(settings.profiles.values().flat_map(|p| p.keys()))
            .chain(settings.suppress.iter().map(|s| &s.rule))
        {
            let (source, code) = match rule.split_once('/') {
                Some((s, c)) => (Some(s), Some(c)),
                None => (None, Some(rule.as_str())),
            };
            add(source, code, None, None);
        }
        let mut out: Vec<RegistryEntry> = rows
            .into_values()
            .map(|(info, findings, path)| {
                let level = path.as_deref().and_then(|p| {
                    let relative = self
                        .owner_root(p)
                        .and_then(|r| p.strip_prefix(r.root()).ok())
                        .unwrap_or(p);
                    self.inspections_for(p).level(
                        info.source.as_deref(),
                        info.code.as_deref(),
                        relative,
                    )
                });
                let level = level.or_else(|| {
                    Inspections::new(settings).level(
                        info.source.as_deref(),
                        info.code.as_deref(),
                        Path::new(""),
                    )
                });
                RegistryEntry {
                    info,
                    findings,
                    level,
                }
            })
            .collect();
        out.sort_by(|a, b| b.findings.cmp(&a.findings).then(a.info.id.cmp(&b.info.id)));
        out.truncate(MAX_REGISTRY);
        out
    }
}

impl Ide {
    /// Write the user's inspection settings in the folder file's format
    /// (`.sorite/inspections.toml`), to share them with a repository or
    /// another machine. The active profile's name is not exported.
    pub fn export_inspection_profile(&self, dest: &Path) -> Result<(), String> {
        let user = &self.settings.inspections;
        let out = WorkspaceInspections {
            rules: user.rules.clone(),
            profiles: user.profiles.clone(),
            suppress: user.suppress.clone(),
            projects: BTreeMap::new(),
            unused: Default::default(),
        };
        let text = toml::to_string_pretty(&out).map_err(|e| e.to_string())?;
        use std::io::Write;
        // Never overwrites: the person picks a new file.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("{}: {e}", dest.display()))
    }

    /// Read an exported file (or a folder's `.sorite/inspections.toml`)
    /// into the user's settings as profile `name`: its rules, then the
    /// rules of its own profile of that name, then its project rules are
    /// not taken (they are folder-specific). Its suppressions are added.
    /// The active profile does not change. Returns the rules imported.
    pub fn import_inspection_profile(&mut self, src: &Path, name: &str) -> Result<usize, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("the profile name is empty or too long".into());
        }
        let meta = std::fs::metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
        if !meta.is_file() {
            return Err(format!("{} is not a file", src.display()));
        }
        if meta.len() > crate::inspections::MAX_WORKSPACE_FILE {
            return Err(format!("{} is too large to import", src.display()));
        }
        let text = std::fs::read_to_string(src).map_err(|e| format!("{}: {e}", src.display()))?;
        let file: WorkspaceInspections =
            toml::from_str(&text).map_err(|e| format!("{}: {}", src.display(), e.message()))?;
        let user = &mut self.settings.inspections;
        if !user.profiles.contains_key(name)
            && user.profiles.len() >= crate::inspections::MAX_PROFILES
        {
            return Err("too many inspection profiles".into());
        }
        let mut rules = file.rules;
        if let Some(own) = file.profiles.get(name) {
            rules.extend(own.iter().map(|(k, v)| (k.clone(), *v)));
        }
        if rules.len() > crate::inspections::MAX_RULES {
            return Err("the file has too many rules".into());
        }
        let count = rules.len();
        let mut suppress = user.suppress.clone();
        for s in file.suppress {
            if !s.rule.is_empty() && !suppress.contains(&s) {
                suppress.push(s);
            }
        }
        if suppress.len() > crate::inspections::MAX_SUPPRESSIONS {
            return Err("too many suppressions".into());
        }
        user.profiles.insert(name.to_owned(), rules);
        user.suppress = suppress;
        self.persist_settings();
        self.reapply_inspections();
        Ok(count)
    }

    /// The inspection profile names offered: the user's and those of the
    /// open folders' files.
    pub fn inspection_profile_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.settings.inspections.profiles.keys().cloned().collect();
        for root in self
            .roots()
            .iter()
            .map(|w| w.root().to_path_buf())
            .collect::<Vec<_>>()
        {
            if let Folder::Read(w) = self.folder_profile(&root) {
                names.extend(w.profiles.keys().cloned());
            }
        }
        names.sort();
        names.dedup();
        names
    }
}

/// Why an in-source suppression is not offered for a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuppressRefusal {
    /// The tool or language defines none Sorite knows; a settings
    /// suppression is still possible.
    NoForm,
    /// The syntax highlighting of the current text is not there yet: ask
    /// again shortly (it has been requested).
    NotReady,
    /// Where the suppression would go is not plain code, or the rule code
    /// cannot be written safely.
    Unsafe(String),
}

impl std::fmt::Display for SuppressRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SuppressRefusal::NoForm => f.write_str(
                "this tool has no in-source suppression Sorite can write; suppress it in the settings instead",
            ),
            SuppressRefusal::NotReady => {
                f.write_str("the file's syntax is still being read; try again in a moment")
            }
            SuppressRefusal::Unsafe(why) => f.write_str(why),
        }
    }
}

impl Ide {
    /// The edit that suppresses diagnostic `index` of open document `id`
    /// the way its tool defines (P4-016), for review: inserts only.
    pub fn suppression_edit(
        &self,
        id: DocumentId,
        index: usize,
    ) -> Result<crate::transaction::EditProposal, SuppressRefusal> {
        use crate::transaction::{
            ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource,
            TextChange,
        };
        use ide_languages::inspections::SuppressForm;
        use ide_languages::syntax::HighlightClass;

        let doc = self
            .documents
            .get(&id)
            .ok_or_else(|| SuppressRefusal::Unsafe("the document is closed".into()))?;
        let d = doc
            .diagnostics
            .get(index)
            .ok_or_else(|| SuppressRefusal::Unsafe("the finding is gone".into()))?;
        let families = self.inspection_families();
        let family = family_of(&families, d.source.as_deref(), d.code.as_deref())
            .ok_or(SuppressRefusal::NoForm)?;
        let form = family.suppress.ok_or(SuppressRefusal::NoForm)?;
        let ext = doc
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if family.suppress_skip_extensions.contains(&ext.as_str()) {
            return Err(SuppressRefusal::Unsafe(format!(
                "a suppression comment is not written in .{ext} files (it could become text)"
            )));
        }
        let code = d.code.as_deref().unwrap_or("");
        let render = |t: &str| {
            SuppressForm::render(t, code).ok_or_else(|| {
                SuppressRefusal::Unsafe(format!("the rule code `{code}` cannot be written safely"))
            })
        };
        let text = &doc.text;
        let first = text.char_to_line(d.range.start);
        let last = text.char_to_line(d.range.end.max(d.range.start));
        let line_string = |line: usize| text.line(line).map(|l| l.to_string()).unwrap_or_default();
        let content = |line: usize| {
            let s = line_string(line);
            s.trim_end_matches(['\n', '\r']).to_owned()
        };
        let line_start = |line: usize| text.line_to_char(line);
        let line_end = |line: usize| line_start(line) + content(line).chars().count();
        let indent = |line: usize| {
            content(line)
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect::<String>()
        };
        let newline = if line_string(first).ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };

        // Strings and comments, from the highlighting of this revision.
        let syntax = doc
            .syntax
            .as_ref()
            .ok_or_else(|| SuppressRefusal::Unsafe("the file has no syntax support".into()))?;
        let revision = doc.revision().0;
        let rope = text.rope();
        let lo = rope.line_to_byte(first.saturating_sub(64));
        let hi = rope.line_to_byte((last + 2).min(text.len_lines()));
        let highlights = syntax
            .highlights
            .as_ref()
            .filter(|h| h.revision == revision && h.window.start <= lo && h.window.end >= hi);
        let Some(highlights) = highlights else {
            let _ = self.syntax_spans(id, first.saturating_sub(64)..last + 2);
            return Err(SuppressRefusal::NotReady);
        };
        if highlights.truncated {
            return Err(SuppressRefusal::Unsafe(
                "the file's highlighting is incomplete here".into(),
            ));
        }
        let quoted = |char_offset: usize| {
            let b = text.char_to_byte(char_offset);
            highlights.spans.iter().any(|s| {
                matches!(s.class, HighlightClass::String | HighlightClass::Comment)
                    && s.bytes.start < b
                    && b < s.bytes.end
            })
        };
        let start_code = |line: usize| line_start(line) + indent(line).chars().count();
        let plain_start = |line: usize| {
            if quoted(start_code(line)) {
                Err(SuppressRefusal::Unsafe(
                    "the line starts inside a string or comment".into(),
                ))
            } else {
                Ok(())
            }
        };
        let plain_end = |line: usize| {
            let end = line_end(line);
            if quoted(end) || content(line).trim_end().ends_with('\\') {
                Err(SuppressRefusal::Unsafe(
                    "the line ends inside a string or comment, or continues on the next".into(),
                ))
            } else {
                Ok(())
            }
        };
        let insert = |at: usize, new_text: String| TextChange {
            range: ChangeRange::Chars(at..at),
            new_text,
            expected: Some(String::new()),
        };
        let edits = match form {
            SuppressForm::LineEnd(t) => {
                plain_end(first)?;
                vec![insert(line_end(first), render(t)?)]
            }
            SuppressForm::LineBefore(t) => {
                plain_start(first)?;
                let i = indent(first);
                vec![insert(
                    line_start(first),
                    format!("{i}{}{newline}", render(t)?),
                )]
            }
            SuppressForm::Around(before, after) => {
                plain_start(first)?;
                plain_end(last)?;
                let i = indent(first);
                let mut out = vec![insert(
                    line_start(first),
                    format!("{i}{}{newline}", render(before)?),
                )];
                let after = render(after)?;
                if last + 1 < text.len_lines() && !line_string(last).is_empty() {
                    out.push(insert(line_start(last + 1), format!("{i}{after}{newline}")));
                } else {
                    out.push(insert(line_end(last), format!("{newline}{i}{after}")));
                }
                out
            }
            SuppressForm::AttributeBefore(t) => {
                plain_start(first)?;
                // Only before a statement or item: the previous code line
                // ends one, opens a block, or is an attribute itself.
                let mut prev = first;
                let starts = loop {
                    if prev == 0 {
                        break true;
                    }
                    prev -= 1;
                    let c = content(prev);
                    let c = c.trim();
                    if c.is_empty() || (c.starts_with("//") && !quoted(start_code(prev))) {
                        continue;
                    }
                    break c.ends_with(';')
                        || c.ends_with('{')
                        || c.ends_with('}')
                        || (c.starts_with("#[") && c.ends_with(']'));
                };
                if !starts {
                    return Err(SuppressRefusal::Unsafe(
                        "the finding is not at the start of a statement or item, where the attribute must go".into(),
                    ));
                }
                let i = indent(first);
                vec![insert(
                    line_start(first),
                    format!("{i}{}{newline}", render(t)?),
                )]
            }
        };
        let rule = rule_names(d.source.as_deref(), d.code.as_deref())
            .into_iter()
            .next()
            .unwrap_or_default();
        Ok(EditProposal {
            title: format!("Suppress {rule}"),
            source: ProposalSource::User,
            explanation: format!(
                "Suppress {rule} on line {} the way {} defines.",
                first + 1,
                d.source.as_deref().unwrap_or("the tool")
            ),
            evidence: vec![d.message.clone()],
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id,
                    revision: doc.revision(),
                },
                edits,
            }],
            resources: Vec::new(),
            kind: ChangeKind::General,
        })
    }

    /// [`Ide::suppression_edit`] for the finding of an open document at
    /// `position` (UTF-16) with that source and code, as the Problems list
    /// names it.
    pub fn suppression_edit_at(
        &self,
        path: &Path,
        position: ide_text::Utf16Position,
        source: Option<&str>,
        code: Option<&str>,
    ) -> Result<crate::transaction::EditProposal, SuppressRefusal> {
        let doc = self
            .documents
            .values()
            .find(|d| d.path == path)
            .ok_or_else(|| SuppressRefusal::Unsafe("open the file first".into()))?;
        let index = doc
            .diagnostics
            .iter()
            .position(|d| {
                d.source.as_deref() == source
                    && d.code.as_deref() == code
                    && doc.text.char_to_utf16(d.range.start) == position
            })
            .ok_or_else(|| SuppressRefusal::Unsafe("the finding is gone".into()))?;
        self.suppression_edit(doc.id, index)
    }

    /// Open the in-source suppression of a finding in the refactoring
    /// preview; nothing changes until the person applies it.
    pub fn propose_suppression(&mut self, id: DocumentId, index: usize) -> Result<(), String> {
        let proposal = self
            .suppression_edit(id, index)
            .map_err(|e| e.to_string())?;
        self.open_refactoring(proposal).map_err(|conflicts| {
            conflicts
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
}
