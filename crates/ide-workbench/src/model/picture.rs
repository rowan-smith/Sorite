//! What is known of an SVG picture that a line names or writes (P4E-032):
//! what the popup of Icon Preview says.

use std::ops::Range;
use std::path::PathBuf;

use ide_core::Ide;
use ide_core::contracts::decorations::{ComputedKind, PictureSource};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;

/// The extension that shows it.
pub const EXTENSION: &str = "sorite.icon-preview";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The file's name, or what the text writes.
    pub name: String,
    pub range: Range<usize>,
    pub source: PictureSource,
    pub path: Option<PathBuf>,
    /// Sentences about it, or why it is not drawn.
    pub about: Result<Vec<String>, String>,
}

/// The picture at the character `offset`, or the first on its line, that is
/// there: its characters and what they are.
pub fn at_line(ide: &Ide, doc: DocumentId, offset: usize) -> Option<(Range<usize>, PictureSource)> {
    let d = ide.document(doc)?;
    let line = d.text.char_to_line(offset.min(d.text.len_chars()));
    let found: Vec<_> = ide
        .decorations(doc, line..line + 1)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Picture { source, .. }) => {
                Some((d.range, source))
            }
            _ => None,
        })
        .filter(|(range, source)| ide.picture_facts(doc, range.clone(), *source).is_some())
        .collect();
    (found.iter())
        .find(|(r, _)| r.start <= offset && offset <= r.end)
        .or(found.first())
        .cloned()
}

pub fn picture(
    ide: &Ide,
    doc: DocumentId,
    range: Range<usize>,
    source: PictureSource,
) -> Option<Shown> {
    let facts = ide.picture_facts(doc, range.clone(), source)?;
    let name = facts.path.as_ref().and_then(|p| p.file_name()).map_or_else(
        || "SVG in this file".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let about = match facts.about {
        Ok(d) => {
            let mut lines = vec![format!("Box: {}", d.view)];
            let own = |c: &&String| !c.eq_ignore_ascii_case("currentColor");
            let colours: Vec<&str> = d.colours.iter().filter(own).map(String::as_str).collect();
            lines.push(if colours.is_empty() {
                "Colours: none of its own. It is shown in the colour of the text.".to_owned()
            } else {
                format!("Colours: {}", colours.join(", "))
            });
            if let Some(path) = &facts.path {
                let folder = ide.owner_root(path);
                let path =
                    folder.map_or_else(|| path.display().to_string(), |w| w.display_path(path));
                lines.push(format!("File: {path}"));
            }
            Ok(lines)
        }
        Err(why) => Err(format!("It cannot be shown: {why}.")),
    };
    Some(Shown {
        name,
        range,
        source,
        path: facts.path,
        about,
    })
}
