//! Find and replace in one document, through the core's search
//! (`ide_core::search`): the same matching (literal or regex, case, whole
//! word, size-limited patterns) as the egui editor. Matches are returned in
//! UTF-16 offsets and tagged with the revision they were found in, so the
//! editor drops answers for text it no longer shows. Replacements are core
//! edits; the editor receives them like any other backend change.
//! [`Owner::compare_with_disk`] returns the file and the buffer for a
//! read-only diff.

use ide_core::search::{MAX_DOCUMENT_MATCHES, SearchQuery, SearchScope};
use serde::{Deserialize, Serialize};

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Longest pattern or replacement accepted (the core also bounds the
/// compiled pattern).
pub const MAX_PATTERN_BYTES: usize = 4096;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireQuery {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// Find in files only: which files to visit. Ignored by find in a
    /// document.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub scope: Option<WireSearchScope>,
}

/// Include and exclude globs, and whether Git-ignored files are searched
/// (see `ide_core::search::SearchScope`).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireSearchScope {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub include_ignored: bool,
}

impl WireQuery {
    pub(crate) fn to_core(&self) -> Result<SearchQuery, BridgeError> {
        if self.pattern.is_empty() || self.pattern.len() > MAX_PATTERN_BYTES {
            return Err(BridgeError::invalid("pattern length"));
        }
        Ok(SearchQuery {
            pattern: self.pattern.clone(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            // The core bounds the number and length of patterns.
            scope: self
                .scope
                .as_ref()
                .map(|s| SearchScope {
                    include: s.include.clone(),
                    exclude: s.exclude.clone(),
                    include_ignored: s.include_ignored,
                })
                .unwrap_or_default(),
        })
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FindReply {
    pub revision: String,
    /// UTF-16 `[from, to)` in document order.
    #[cfg_attr(feature = "ts", ts(type = "[number, number][]"))]
    pub matches: Vec<(usize, usize)>,
    /// More matches exist than were returned.
    pub truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ReplaceReply {
    /// `count` matches were replaced as one undo step.
    Replaced { count: usize },
    /// The document moved on since `revision`, or the range is no longer
    /// a match: search again.
    Stale,
}

/// The file on disk and the buffer, for a read-only comparison.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompareReply {
    /// The file's content (line endings as the buffer has them).
    pub disk: String,
    pub buffer: String,
    /// The buffer's revision.
    pub revision: String,
}

impl Owner {
    /// Read the file behind `doc` with the core's bounded reader (the same
    /// size limit as open; on the owner thread, as the egui Compare does).
    pub fn compare_with_disk(&self, doc: &str) -> Result<CompareReply, BridgeError> {
        let id = self.document_id(doc)?;
        let document = self.ide.document(id).expect("exists");
        if document.untitled {
            return Err(BridgeError::Refused("the buffer has no file yet".into()));
        }
        let disk = self
            .ide
            .disk_text(id)
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        Ok(CompareReply {
            disk,
            buffer: document.text.text(),
            revision: document.text.revision().0.to_string(),
        })
    }

    pub fn find_in_document(&self, doc: &str, query: &WireQuery) -> Result<FindReply, BridgeError> {
        let id = self.document_id(doc)?;
        let query = query.to_core()?;
        let found = self
            .ide
            .find_in_document(id, &query)
            .map_err(BridgeError::invalid)?;
        let text = &self.ide.document(id).expect("exists").text;
        Ok(FindReply {
            revision: text.revision().0.to_string(),
            truncated: found.len() >= MAX_DOCUMENT_MATCHES,
            matches: found
                .into_iter()
                .map(|r| {
                    (
                        text.char_to_utf16_offset(r.start),
                        text.char_to_utf16_offset(r.end),
                    )
                })
                .collect(),
        })
    }

    /// Replace one match (`at`, UTF-16) or, without `at`, every match. The
    /// request names the revision its matches came from.
    pub fn replace_in_document(
        &mut self,
        doc: &str,
        query: &WireQuery,
        replacement: &str,
        revision: &str,
        at: Option<(usize, usize)>,
    ) -> Result<ReplaceReply, BridgeError> {
        let id = self.document_id(doc)?;
        let query = query.to_core()?;
        if replacement.len() > MAX_PATTERN_BYTES {
            return Err(BridgeError::invalid("replacement length"));
        }
        let text = &self.ide.document(id).expect("exists").text;
        if text.revision().0.to_string() != revision {
            return Ok(ReplaceReply::Stale);
        }
        let count = match at {
            Some((from, to)) => {
                let (Some(from), Some(to)) = (
                    text.checked_utf16_offset_to_char(from),
                    text.checked_utf16_offset_to_char(to),
                ) else {
                    return Err(BridgeError::invalid("match range"));
                };
                let replaced = self
                    .ide
                    .replace_match(id, &query, from..to, replacement)
                    .map_err(BridgeError::invalid)?;
                if !replaced {
                    return Ok(ReplaceReply::Stale);
                }
                1
            }
            None => self
                .ide
                .replace_all(id, &query, replacement)
                .map_err(BridgeError::invalid)?,
        };
        Ok(ReplaceReply::Replaced { count })
    }
}
