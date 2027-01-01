//! Rainbow Brackets (`sorite.rainbow-brackets/brackets`): brackets drawn
//! in the `editor.bracketNesting` role of their nesting level, skipping
//! comments and strings, with unmatched closing brackets in the error
//! colour.
//!
//! State: every reading the lexer could not decide between (see
//! [`crate::lexical`]), each with its mode and its stack of open bracket
//! kinds. A bracket is coloured only where every reading agrees; a state
//! too deep or too ambiguous to hold makes the rest of the document
//! unresolved instead of guessed.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, RoleRef, ScanContext, ScanProvider, ScanState,
    Unresolved,
};

use crate::lexical::{self, Event, Reading};

pub const ID: &str = "sorite.rainbow-brackets/brackets";
const ROLE: &str = "editor.bracketNesting";

/// Setting ids, as `extensions/editor/rainbow/brackets/extension.toml` declares.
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
        lexical::encode(&[Reading::start()])
            .and_then(|bytes| ScanState::new(bytes).ok())
            .unwrap_or_default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let rules = lexical::rules(cx.language).ok_or(Unresolved)?;
        let readings = lexical::decode(state.bytes()).ok_or(Unresolved)?;
        let chars: Vec<char> = line.text.chars().collect();
        let (next, events) =
            lexical::line(rules, &chars, &readings, pairs_on(cx)).ok_or(Unresolved)?;
        let next = lexical::encode(&next).ok_or(Unresolved)?;
        *state = ScanState::new(next)?;
        if let Some(out) = out {
            let unmatched = cx.bool("unmatched", true);
            for event in events {
                let (at, kind) = match event {
                    Event::Bracket { at, level } => match RoleRef::cycling(ROLE, level) {
                        Some(role) => (at, ComputedKind::Foreground(role)),
                        None => continue,
                    },
                    Event::Unmatched { at } if unmatched => (at, ComputedKind::Error),
                    Event::Unmatched { .. }
                    | Event::Text { .. }
                    | Event::Number { .. }
                    | Event::Comment { .. } => continue,
                };
                out.push(ComputedDecoration {
                    range: line.start + at..line.start + at + 1,
                    kind,
                });
            }
        }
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
            comments: Default::default(),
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
            comments: Default::default(),
            settings: &|_| None,
        };
        let scan = |depth: usize| {
            let mut state = Brackets.initial(&cx);
            let text = "(".repeat(depth);
            let line = Line {
                number: 0,
                text: &text,
                start: 0,
            };
            Brackets.scan(&cx, line, &mut state, None)
        };
        assert_eq!(scan(300), Err(Unresolved));
        assert!(scan(200).is_ok());
    }

    #[test]
    fn javascript_regex_and_cpp_raw_strings() {
        // A regex holding brackets is skipped, so the depth stays right.
        assert_eq!(levels("javascript", "f(/[(]/.test(s))"), "1221");
        // After `)` a `/` may divide or start a regex: brackets whose
        // colour depends on the reading are left out, the rest drawn. The
        // readings' stacks still differ afterwards, so later brackets stay
        // uncoloured rather than guessed.
        assert_eq!(levels("javascript", "if (a) /(/.test(s) {\n}\n(x)"), "11");
        // Where the readings meet again, colouring resumes.
        assert_eq!(levels("javascript", "x = (a) / 2 / (b)\n[c]"), "111111");
        assert_eq!(levels("cpp", "f(R\"x()\n)\")x\", [1]);"), "1221");
    }
}
