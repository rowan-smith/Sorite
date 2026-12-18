//! Links in AI answers (Phase 3 036): which names in an answer the
//! conversation may turn into links, decided by the core for every
//! frontend.
//!
//! - **Files**: `path` or `path:line` naming a file that exists inside an
//!   open root (after the root's label when several are open) and that the
//!   outbound path policy would share. URLs, absolute paths and anything
//!   outside stay plain text.
//! - **Symbols**: a name in backticks (`parse_config`, `Config::load`)
//!   matching a symbol of the current outline (the active document's, at
//!   its current revision). The last segment is matched, exactly. Nothing
//!   is asked of a language server, and nothing is guessed.
//!
//! A link is a place to open, never an action. Bounded by [`MAX_LINKS`].

use std::path::{Path, PathBuf};

use crate::Ide;

/// Most links one answer gets.
pub const MAX_LINKS: usize = 32;
/// Longest token considered.
const MAX_TOKEN_CHARS: usize = 400;

/// One link in an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerLink {
    /// A file inside an open root; `line` is 1-based.
    File {
        /// As written in the answer.
        text: String,
        path: PathBuf,
        line: Option<u32>,
    },
    /// A symbol of the current outline.
    Symbol {
        /// As written in the answer, without the backticks.
        text: String,
        path: PathBuf,
        /// 1-based line of the symbol's name.
        line: u32,
    },
}

impl Ide {
    /// The links in an AI answer `text` (see the module documentation).
    pub fn ai_answer_links(&self, text: &str) -> Vec<AnswerLink> {
        let mut links = Vec::new();
        for raw in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,".contains(c)) {
            if links.len() >= MAX_LINKS {
                return links;
            }
            let token = raw.trim_end_matches(['.', ':', ';']);
            if token.is_empty() || token.len() > MAX_TOKEN_CHARS || token.contains("://") {
                continue;
            }
            if let Some(link) = self.file_link(token)
                && !links.contains(&link)
            {
                links.push(link);
            }
        }
        for name in backticked(text) {
            if links.len() >= MAX_LINKS {
                break;
            }
            if let Some(link) = self.symbol_link(name)
                && !links.contains(&link)
            {
                links.push(link);
            }
        }
        links
    }

    fn file_link(&self, token: &str) -> Option<AnswerLink> {
        let (path, line) = match token.rsplit_once(':') {
            Some((p, l)) if !l.is_empty() && l.chars().all(|c| c.is_ascii_digit()) => {
                (p, Some(l.parse::<u32>().ok().filter(|l| *l > 0)?))
            }
            _ => (token, None),
        };
        // Only relative names with an extension: plain words stay words.
        if Path::new(path).extension().is_none() || ide_ai::edit::check_relative(path).is_err() {
            return None;
        }
        let roots = self.roots();
        let (root, inner) = match path.split_once('/') {
            Some((label, rest)) if roots.len() > 1 => match self.root_by_label(label) {
                Some(r) => (r.root().to_path_buf(), rest),
                None => (roots.first()?.root().to_path_buf(), path),
            },
            _ => (roots.first()?.root().to_path_buf(), path),
        };
        let files = crate::workspace_fs::WorkspaceFs::open(&root).ok()?;
        let rel = files.relative(Path::new(inner)).ok()?;
        if !matches!(files.check_file(&rel), Ok(true)) {
            return None;
        }
        let full = files.join(&rel);
        self.share_path(&full).ok()?;
        Some(AnswerLink::File {
            text: token.to_owned(),
            path: full,
            line,
        })
    }

    fn symbol_link(&self, name: &str) -> Option<AnswerLink> {
        let last = name
            .rsplit(['.', ':'])
            .find(|s| !s.is_empty())?
            .trim_end_matches("()");
        if last.is_empty()
            || !last
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            return None;
        }
        let doc = self.outline_document()?;
        let outline = self.outline(doc)?;
        let document = self.document(doc)?;
        self.share_path(&document.path).ok()?;
        let entry = outline.entries.iter().find(|e| e.name == last)?;
        let line = document
            .text
            .char_to_line(entry.selection.start.min(document.text.len_chars()));
        Some(AnswerLink::Symbol {
            text: name.to_owned(),
            path: document.path.clone(),
            line: u32::try_from(line + 1).unwrap_or(u32::MAX),
        })
    }
}

/// Names written in single backticks (not code fences), bounded.
fn backticked(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        if let Some(fenced) = after.strip_prefix("``") {
            // A fence: skip to its end.
            match fenced.find("```") {
                Some(end) => rest = &fenced[end + 3..],
                None => break,
            }
            continue;
        }
        let Some(end) = after.find('`') else { break };
        let name = after[..end].trim();
        if !name.is_empty() && name.len() <= 200 && !name.contains(char::is_whitespace) {
            out.push(name);
        }
        rest = &after[end + 1..];
        if out.len() >= MAX_LINKS {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::backticked;

    #[test]
    fn backticked_names_skip_fences_and_phrases() {
        assert_eq!(
            backticked("call `load` then `Config::save()`, not `two words`\n```\n`x`\n```\n`y`"),
            ["load", "Config::save()", "y"]
        );
    }
}
