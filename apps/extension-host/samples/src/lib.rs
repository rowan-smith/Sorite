//! The work of three ordinary extensions, apart from how they are run, so
//! the same code can be measured as machine code and in the interpreter.

use std::collections::BTreeMap;

use ide_extension_channel::{Answer, Item};

/// Answers events: keeps the open notes of every file that was saved.
#[derive(Default)]
pub struct Notes {
    files: BTreeMap<String, Vec<(u32, String)>>,
}

impl Notes {
    /// The file was saved with this text: the notes of all files.
    pub fn saved(&mut self, path: &str, text: &str) -> Answer {
        let mut found = Vec::new();
        for (line, content) in (1..).zip(text.lines()) {
            let note = ["TODO", "FIXME", "HACK"]
                .iter()
                .filter_map(|mark| content.find(mark))
                .min();
            if let Some(at) = note {
                found.push((line, content[at..].trim().to_owned()));
            }
        }
        self.files.insert(path.to_owned(), found);
        let items = self.files.iter().flat_map(|(path, notes)| {
            notes.iter().map(|(line, text)| Item {
                text: text.clone(),
                path: Some(path.clone()),
                line: Some(*line),
            })
        });
        Answer::Items {
            items: items.collect(),
            cut: false,
        }
    }
}

/// A language tool: checks a TOML file and puts its tables in order.
pub fn toml(text: &str) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    document.sort_values();
    Ok(document.to_string())
}

/// A conversion: Markdown to HTML.
pub fn markdown(text: &str) -> String {
    let mut html = String::with_capacity(text.len() * 3 / 2);
    pulldown_cmark::html::push_html(
        &mut html,
        pulldown_cmark::Parser::new_ext(text, pulldown_cmark::Options::all()),
    );
    html
}
