//! References inside structured files that extensions describe (DS-014):
//! a value that names a key of the same file, and one that names a file of
//! the workspace. Go to Definition, Find References and completion use
//! them; nothing is reported about a name that is not there, because
//! another file can define it.

use ide_extensions::project_data::{FileReference, NameReference, ReferenceContribution};
use ide_languages::lsp::lsp_types;
use ide_languages::structured::context::Context;
use ide_languages::structured::references::{FileRule, NameRule, Part, Pattern, References};
use ide_languages::structured::{Analysis, Format};

use crate::documents::DocumentId;
use crate::session::supporting::StructuredCompletion;
use crate::{Ide, Notice};

/// The references of the files one contribution names.
#[derive(Debug)]
pub(crate) struct FileReferences {
    files: ide_schemas::FilePatterns,
    references: References,
}

fn patterns(from: &[String]) -> Result<Vec<Pattern>, String> {
    from.iter().map(|p| Pattern::parse(p)).collect()
}

/// The rules of a contribution, or why they cannot be used.
pub(crate) fn compile(c: &ReferenceContribution) -> Result<FileReferences, String> {
    let name = |r: &NameReference| {
        Ok::<_, String>(NameRule {
            from: patterns(&r.from)?,
            to: r.to.split('/').map(str::to_owned).collect(),
            part: Part {
                after: r.after.clone(),
                until: r.until.clone(),
                unless: r.unless.clone(),
            },
        })
    };
    let file = |r: &FileReference| {
        Ok::<_, String>(FileRule {
            from: patterns(&r.from)?,
            part: Part {
                after: r.after.clone(),
                until: r.until.clone(),
                unless: r.unless.clone(),
            },
            folder: r.folder.clone(),
            index: r.index.clone(),
        })
    };
    Ok(FileReferences {
        files: ide_schemas::FilePatterns::new(&c.files),
        references: References {
            names: c.names.iter().map(name).collect::<Result<_, _>>()?,
            files: c.paths.iter().map(file).collect::<Result<_, _>>()?,
        },
    })
}

impl Ide {
    /// The references of the file `id` shows, the first that name it.
    fn references_of(&self, id: DocumentId) -> Option<&References> {
        let path = &self.documents.get(&id)?.path;
        self.supporting
            .references
            .iter()
            .find(|r| r.files.matches(path))
            .map(|r| &r.references)
    }

    /// Go to Definition by a contributed reference. `false` when the caret
    /// is on none.
    pub(crate) fn reference_definition(&mut self, id: DocumentId, a: &Analysis) -> bool {
        let Some(caret) = self.documents.get(&id).map(|d| d.selection.head) else {
            return false;
        };
        let Some(references) = self.references_of(id) else {
            return false;
        };
        if let Some(at) = references
            .name_at(a, caret)
            .and_then(|n| References::definition(a, n.to, &n.name))
        {
            self.go_to_char(id, at.start);
            return true;
        }
        let Some(file) = references.file_at(a, caret) else {
            return false;
        };
        match self.referenced_file(id, &file) {
            Ok(target) => {
                let mut events = Vec::new();
                let top = ide_text::Utf16Position::default();
                self.go_to_path(&target, top, &mut events);
                self.pending_events.extend(events);
                (self.waker)();
            }
            Err(why) => self.notices.push(Notice::Info(why)),
        }
        true
    }

    /// The file a value names. Only files of the document's workspace
    /// folder are looked at.
    fn referenced_file(
        &self,
        id: DocumentId,
        file: &ide_languages::structured::references::FileValue,
    ) -> Result<std::path::PathBuf, String> {
        let written = match &file.folder {
            Some(folder) => format!("{}/{}", folder.trim_end_matches('/'), file.value),
            None => file.value.clone(),
        };
        let base = self
            .workspace_base(id)
            .ok_or("Files are opened only from inside a workspace folder")?;
        // A variable has its value only where the file is used.
        if written.contains('$') {
            return Err(format!("{written} has a variable in it"));
        }
        // `/` begins at the root of the computer here, not of the folder.
        let target = Some(&written)
            .filter(|w| !w.starts_with(['/', '~']))
            .and_then(|w| base.resolve(w))
            .ok_or_else(|| format!("{written} is outside the workspace folder"))?;
        if target.is_dir() {
            let inside = file
                .index
                .iter()
                .filter_map(|name| base.resolve(&format!("{written}/{name}")));
            let mut inside = inside.filter(|p| p.is_file());
            return inside.next().ok_or_else(|| match file.index.first() {
                Some(name) => format!("{written} has no {name}"),
                None => format!("{written} is a folder"),
            });
        }
        if target.is_file() {
            Ok(target)
        } else {
            Err(format!("No file {written}"))
        }
    }

    /// Find References of a name in its file.
    pub(crate) fn reference_uses(
        &self,
        id: DocumentId,
        a: &Analysis,
    ) -> Option<crate::semantics::LocationList> {
        let references = self.references_of(id)?;
        let name = references.name_at(a, self.documents.get(&id)?.selection.head)?;
        let definition = References::definition(a, name.to, &name.name)?;
        let uses = references.uses(a, name.to, &name.name);
        Some(self.locations_in(id, &name.name, definition, &uses))
    }

    /// The names that fit at the caret.
    pub(crate) fn reference_completions(
        &self,
        id: DocumentId,
        format: Format,
        a: &Analysis,
        ctx: &Context,
        before: &str,
    ) -> Vec<StructuredCompletion> {
        let Some(references) = self.references_of(id) else {
            return Vec::new();
        };
        let line = before.rsplit('\n').next().unwrap_or(before);
        let kept = line.chars().count().saturating_sub(ctx.typed);
        let line: String = line.chars().take(kept).collect();
        let item = |name: String, key: bool| StructuredCompletion {
            insert: match (format, key) {
                (Format::Yaml, true) => format!("{name}: "),
                _ => name.clone(),
            },
            label: name,
            kind: lsp_types::CompletionItemKind::REFERENCE,
            detail: None,
            documentation: None,
            deprecated: false,
        };
        let values = ctx.value.iter().flat_map(|path| {
            let names = references.proposals(a, path, false, &line);
            names.into_iter().map(|n| item(n, false))
        });
        let keys = ctx.keys.iter().flat_map(|path| {
            let names = references.proposals(a, path, true, &line);
            names.into_iter().map(|n| item(n, true))
        });
        values.chain(keys).collect()
    }
}
