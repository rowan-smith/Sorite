//! Rainbow Brackets (`sorite.rainbow-brackets/brackets`): brackets drawn
//! in the `editor.bracketNesting` role of their nesting level, skipping
//! comments and strings, with unmatched closing brackets in the error
//! colour.
//!
//! State: the lexical mode (two bytes), then the stack of open bracket
//! kinds (one byte each). A stack deeper than the state can hold makes
//! the rest of the document unresolved instead of guessed.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, MAX_STATE_BYTES, RoleRef, ScanContext, ScanProvider,
    ScanState, Unresolved,
};

use crate::lexical::{self, Mode};

pub const ID: &str = "sorite.rainbow-brackets/brackets";
const ROLE: &str = "editor.bracketNesting";
/// Most open brackets the state tracks.
pub const MAX_DEPTH: usize = MAX_STATE_BYTES - 2;

/// Setting ids, as `extensions/rainbow-brackets/extension.toml` declares.
const PAIRS: [(char, char, &str); 3] = [
    ('(', ')', "round"),
    ('[', ']', "square"),
    ('{', '}', "curly"),
];

const SAMPLE: &str = "fn main() {\n    let v = vec![(1, [2, 3]), (4, [5])];\n    if v.iter().any(|(a, b)| { b.len() > *a }) {\n        println!(\"({})\", v.len());\n    }\n}\n)";

#[derive(Debug, Default)]
pub struct Brackets;

fn pairs_on(cx: &ScanContext) -> [bool; 3] {
    PAIRS.map(|(_, _, key)| cx.bool(key, true))
}

impl ScanProvider for Brackets {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        lexical::rules(language).is_some()
    }

    fn state_settings(&self) -> &[&str] {
        &["round", "square", "curly"]
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("rust", SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        ScanState::new(Mode::Code.encode().to_vec()).unwrap_or_default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        mut out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let rules = lexical::rules(cx.language).ok_or(Unresolved)?;
        let bytes = state.bytes();
        let mode = match bytes {
            [a, b, ..] => Mode::decode([*a, *b]).ok_or(Unresolved)?,
            _ => Mode::Code,
        };
        let mut stack: Vec<u8> = bytes.get(2..).unwrap_or_default().to_vec();
        let on = pairs_on(cx);
        let unmatched = cx.bool("unmatched", true);
        let chars: Vec<char> = line.text.chars().collect();
        let mut deep = false;
        let mut push = |at: usize, kind: ComputedKind| {
            if let Some(out) = out.as_deref_mut() {
                out.push(ComputedDecoration {
                    range: line.start + at..line.start + at + 1,
                    kind,
                });
            }
        };
        let end = lexical::walk(rules, &chars, mode, |i, c| {
            if !matches!(c, '(' | ')' | '[' | ']' | '{' | '}') {
                return;
            }
            for (k, (open, close, _)) in PAIRS.iter().enumerate() {
                if !on[k] {
                    continue;
                }
                let kind = k as u8;
                if c == *open {
                    if stack.len() >= MAX_DEPTH {
                        deep = true;
                        return;
                    }
                    if let Some(role) = RoleRef::cycling(ROLE, stack.len()) {
                        push(i, ComputedKind::Foreground(role));
                    }
                    stack.push(kind);
                } else if c == *close {
                    // Recover from unclosed inner brackets: close the
                    // nearest open bracket of this kind.
                    match stack.iter().rposition(|s| *s == kind) {
                        Some(level) => {
                            stack.truncate(level);
                            if let Some(role) = RoleRef::cycling(ROLE, level) {
                                push(i, ComputedKind::Foreground(role));
                            }
                        }
                        None if unmatched => push(i, ComputedKind::Error),
                        None => {}
                    }
                }
            }
        })
        .ok_or(Unresolved)?;
        if deep {
            return Err(Unresolved);
        }
        let mut next = end.encode().to_vec();
        next.extend_from_slice(&stack);
        *state = ScanState::new(next)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    fn run(language: &str, text: &str, off: &[&str]) -> Vec<(usize, String)> {
        let settings = |key: &str| off.contains(&key).then_some(SettingValue::Bool(false));
        let cx = ScanContext {
            language,
            tab_size: 4,
            settings: &settings,
        };
        let mut state = Brackets.initial(&cx);
        let mut out = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            Brackets
                .scan(
                    &cx,
                    Line {
                        number,
                        text: line,
                        start,
                    },
                    &mut state,
                    Some(&mut out),
                )
                .unwrap();
            start += line.chars().count() + 1;
        }
        out.into_iter()
            .map(|d| {
                let name = match d.kind {
                    ComputedKind::Foreground(r) => r.index.to_string(),
                    ComputedKind::Error => "E".into(),
                    other => panic!("{other:?}"),
                };
                (d.range.start, name)
            })
            .collect()
    }

    fn levels(language: &str, text: &str) -> String {
        run(language, text, &[])
            .into_iter()
            .map(|(_, n)| n)
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn depth_across_lines_strings_and_comments() {
        assert_eq!(levels("rust", "f(a[{x}])"), "123321");
        assert_eq!(
            levels("rust", "f(\"(\", /* ( */\n  g(')', \"\n)\"),\n)"),
            "1221"
        );
        // A comment opened on one line hides brackets on the next.
        assert_eq!(levels("c", "( /*\n ) ( \n */ )"), "11");
        assert_eq!(levels("python", "f(\"\"\"\n(\n\"\"\")"), "11");
    }

    #[test]
    fn unmatched_and_recovery() {
        // `]` with nothing open is an error; `}` closes past an unclosed `(`.
        assert_eq!(levels("rust", "] { ( }"), "E121");
        assert_eq!(run("rust", "]", &["unmatched"]), Vec::new());
        // Six roles cycle.
        assert_eq!(levels("json", "[[[[[[[]]]]]]]"), "12345611654321");
    }

    #[test]
    fn disabled_pairs_are_neither_coloured_nor_counted() {
        assert_eq!(
            run("rust", "{ ( [ ] ) }", &["round"])
                .into_iter()
                .map(|(at, n)| format!("{at}:{n}"))
                .collect::<Vec<_>>(),
            ["0:1", "4:2", "6:2", "10:1"]
        );
        assert!(!Brackets.applies_to("markdown"));
    }

    #[test]
    fn too_deep_is_unresolved_not_guessed() {
        let cx = ScanContext {
            language: "rust",
            tab_size: 4,
            settings: &|_| None,
        };
        let mut state = Brackets.initial(&cx);
        let text = "(".repeat(MAX_DEPTH + 1);
        let line = Line {
            number: 0,
            text: &text,
            start: 0,
        };
        assert_eq!(Brackets.scan(&cx, line, &mut state, None), Err(Unresolved));
        let mut state = Brackets.initial(&cx);
        let text = "(".repeat(MAX_DEPTH);
        let line = Line {
            number: 0,
            text: &text,
            start: 0,
        };
        assert!(Brackets.scan(&cx, line, &mut state, None).is_ok());
    }
}
