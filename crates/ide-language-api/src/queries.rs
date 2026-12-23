//! Reading query pipelines (contract 3.27, ADR 0108 stage 2).
//!
//! Two readers produce the same shape ([`ReadQuery`]): a provider's syntax
//! reader, at once and by name only, and an extension inside the language
//! server, from the compiler. The host turns either into
//! [`ide_contracts::QueryFact`]s, adding the document, its revision, the
//! source and the confidence, so a reader cannot claim those for itself.

use ide_contracts::Position;
pub use ide_contracts::{QueryEvidence, QueryExecution, QueryFlow, QueryForm};
use serde::{Deserialize, Serialize};

/// Most queries read of one document, and most operators of one query.
pub const MAX_QUERIES: usize = 500;
pub const MAX_QUERY_STEPS: usize = 100;
/// Longest name or type kept, in bytes.
pub const MAX_QUERY_TEXT: usize = 2048;
/// Largest answer of a server extension, in bytes.
pub const MAX_QUERY_REPLY: usize = 4 * 1024 * 1024;

/// A provider's part in reading queries.
pub trait QuerySupport: Send + Sync {
    /// What syntax alone shows of the queries in `text`. Names are not
    /// resolved, so a step has no symbol and no type, and its execution is
    /// what the standard operator of that name does
    /// ([`QueryEvidence::Name`]). `None` when the text is not read.
    fn preliminary(&self, text: &str) -> Option<Vec<ReadQuery>>;

    /// The build context to ask the server for, from the project's
    /// explicit selections (key and value): for .NET, the target
    /// framework. `None`: the server's default.
    fn context(&self, _selected: &[(String, String)]) -> Option<String> {
        None
    }
}

/// A place in the document that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct At {
    pub line: u32,
    /// UTF-16 code units, as in LSP.
    pub character: u32,
}

impl From<At> for Position {
    fn from(a: At) -> Self {
        Position {
            line: a.line,
            character: a.character,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReadQuery {
    pub start: At,
    pub end: At,
    pub form: QueryForm,
    pub source: ReadSource,
    pub steps: Vec<ReadStep>,
    #[serde(default)]
    pub iterated: bool,
    #[serde(default)]
    /// See [`QueryFact::quoted`](ide_contracts::QueryFact::quoted).
    pub quoted: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReadSource {
    pub start: At,
    pub end: At,
    #[serde(rename = "type", default)]
    pub type_name: String,
    #[serde(default)]
    pub element: Option<String>,
    #[serde(default)]
    pub flow: QueryFlow,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReadStep {
    pub name: String,
    pub start: At,
    pub end: At,
    /// The provider's stable id of the bound method.
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub container: String,
    #[serde(rename = "type", default)]
    pub type_name: String,
    #[serde(default)]
    pub element: Option<String>,
    #[serde(default)]
    pub flow: QueryFlow,
    #[serde(default)]
    pub execution: QueryExecution,
    #[serde(default)]
    pub evidence: QueryEvidence,
}

/// An extension's answer about one document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QueryReply {
    pub contract: u32,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub project: String,
    /// The build context answered for, and all the document has.
    #[serde(default)]
    pub framework: Option<String>,
    #[serde(default)]
    pub frameworks: Vec<String>,
    /// [`checksum`] of the text that was analysed.
    #[serde(default)]
    pub checksum: String,
    /// The document does not compile, so queries may be missing.
    #[serde(default)]
    pub incomplete: bool,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub chains: Vec<ReadQuery>,
}

impl QueryReply {
    /// Check an answer against `contract` and the bounds above: anything
    /// outside them is refused whole.
    pub fn parse(json: &str, contract: u32) -> Result<Self, String> {
        if json.len() > MAX_QUERY_REPLY {
            return Err("the extension's answer is too large".into());
        }
        let reply: Self = serde_json::from_str(json)
            .map_err(|e| format!("the extension's answer is malformed: {e}"))?;
        if reply.contract != contract {
            return Err(format!(
                "the extension answers contract {}, not {contract}",
                reply.contract
            ));
        }
        if let Some(why) = &reply.error {
            return Err(why.chars().take(MAX_QUERY_TEXT).collect());
        }
        let fits = |s: &str| s.len() <= MAX_QUERY_TEXT && !s.chars().any(char::is_control);
        let place = |s: At, e: At| (s.line, s.character) <= (e.line, e.character);
        let ok = reply.chains.len() <= MAX_QUERIES
            && reply.frameworks.len() <= MAX_QUERY_STEPS
            && reply.frameworks.iter().all(|f| fits(f))
            && fits(&reply.project)
            && reply.chains.iter().all(|c| {
                c.steps.len() <= MAX_QUERY_STEPS
                    && place(c.start, c.end)
                    && place(c.source.start, c.source.end)
                    && fits(&c.source.type_name)
                    && c.source.element.as_deref().is_none_or(fits)
                    && c.steps.iter().all(|s| {
                        place(s.start, s.end)
                            && fits(&s.name)
                            && fits(&s.container)
                            && fits(&s.type_name)
                            && s.element.as_deref().is_none_or(fits)
                            && s.symbol.as_deref().is_none_or(fits)
                    })
            });
        if ok {
            Ok(reply)
        } else {
            Err("the extension's answer is outside the agreed limits".into())
        }
    }
}

/// FNV-1a (64 bits, hexadecimal) of a document's text: shows that the
/// extension analysed the text the host has, not that it is authentic.
pub fn checksum(text: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for b in text.bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(change: impl FnOnce(&mut QueryReply)) -> String {
        let mut r = QueryReply {
            contract: 1,
            chains: vec![ReadQuery {
                steps: vec![ReadStep {
                    name: "Where".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        change(&mut r);
        serde_json::to_string(&r).unwrap()
    }

    #[test]
    fn answers_outside_the_contract_are_refused_whole() {
        assert!(QueryReply::parse(&reply(|_| {}), 1).is_ok());
        for (json, says) in [
            (reply(|r| r.contract = 2), "contract 2"),
            (reply(|r| r.error = Some("no model".into())), "no model"),
            ("[]".into(), "malformed"),
            (
                r#"{"contract":1,"chains":[{"form":"spell"}]}"#.into(),
                "malformed",
            ),
            (
                reply(|r| r.chains[0].steps[0].name = "x".repeat(MAX_QUERY_TEXT + 1)),
                "limits",
            ),
            (
                reply(|r| r.chains[0].steps[0].name = "a\u{1b}[31m".into()),
                "limits",
            ),
            (
                reply(|r| r.chains = vec![ReadQuery::default(); MAX_QUERIES + 1]),
                "limits",
            ),
            (reply(|r| r.chains[0].start.line = 3), "limits"),
        ] {
            let err = QueryReply::parse(&json, 1).unwrap_err();
            assert!(err.contains(says), "{err}");
        }
    }

    #[test]
    fn the_checksum_is_fnv_1a() {
        assert_eq!(checksum(""), "cbf29ce484222325");
        assert_eq!(checksum("a"), "af63dc4c8601ec8c");
    }
}
