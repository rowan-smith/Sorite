//! Rainbow Indents (`sorite.rainbow-indents/indents`): indentation guides
//! in the `editor.indentNesting` role of their level.
//!
//! Indentation is measured in visual columns (a tab moves to the next
//! multiple of the document's tab size), so spaces, tabs and mixed
//! indentation give the same guides. The state is the stack of
//! indentation columns of the enclosing lines: a line's guides are drawn
//! at the columns of the lines that enclose it, so irregular indentation
//! needs no guessed indent unit. A blank line shows the guides of the
//! line before it, and so does a line inside a comment or text in quotes,
//! in the languages the shared lexer reads. The host marks the guide of the
//! block around the caret as active.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, GuideStyle, Line, MAX_STATE_BYTES, RoleRef, ScanContext,
    ScanProvider, ScanState, Unresolved,
};
use ide_text::indentation;

use crate::lexical::{self, Mode, Reading};

pub const ID: &str = "sorite.rainbow-indents/indents";
const ROLE: &str = "editor.indentNesting";
/// Most enclosing levels the state tracks (two bytes each, beside the two
/// that head the state).
pub const MAX_LEVELS: usize = MAX_STATE_BYTES / 2 - 1;
/// Languages whose lines that begin with `#` are for the compiler's first
/// pass and stand where they like.
const DIRECTIVES: [&str; 3] = ["c", "cpp", "csharp"];
/// Indentation columns past this are unresolved.
const MAX_COLUMN: u32 = u16::MAX as u32;

const SAMPLE: &str =
    "def main():\n    for row in rows:\n        if row:\n            print(row)\n\n    return 0\n";

#[derive(Debug, Default)]
pub struct Indents;

fn is_directive(text: &str) -> bool {
    text.trim_start().starts_with('#')
}

/// The blanks that the outermost indented line around a place begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Blank {
    #[default]
    None,
    Space,
    Tab,
}

/// What is known before a line: the columns of the lines around it and, in
/// a language whose text in quotes and comments can be told apart, where a
/// lexer is. The lexer is dropped, and indentation alone goes on, once the
/// text has more readings than it follows or the state grows too long.
#[derive(Debug, Default)]
struct Place {
    columns: Vec<u16>,
    blank: Blank,
    readings: Option<Vec<Reading>>,
}

impl Place {
    fn decode(state: &ScanState) -> Option<Place> {
        let Some((&[blank, length], rest)) = state.bytes().split_first_chunk::<2>() else {
            return Some(Place::default());
        };
        let (lexer, columns) = rest.split_at_checked(usize::from(length))?;
        Some(Place {
            columns: columns
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect(),
            blank: match blank {
                1 => Blank::Space,
                2 => Blank::Tab,
                _ => Blank::None,
            },
            readings: if lexer.is_empty() {
                None
            } else {
                Some(lexical::decode(lexer)?)
            },
        })
    }

    fn encode(&self) -> Result<ScanState, Unresolved> {
        let room = MAX_STATE_BYTES - 2 - 2 * self.columns.len().min(MAX_LEVELS);
        let lexer = self
            .readings
            .as_ref()
            .and_then(|r| lexical::encode(r))
            .filter(|l| l.len() <= room && u8::try_from(l.len()).is_ok())
            .unwrap_or_default();
        let mut bytes = vec![
            match self.blank {
                Blank::None => 0,
                Blank::Space => 1,
                Blank::Tab => 2,
            },
            u8::try_from(lexer.len()).unwrap_or(0),
        ];
        bytes.extend(lexer);
        bytes.extend(self.columns.iter().flat_map(|c| c.to_le_bytes()));
        ScanState::new(bytes)
    }

    /// Whether the line begins inside a comment or text in quotes, however
    /// the text before it is read.
    fn in_text(&self) -> bool {
        self.readings
            .as_ref()
            .is_some_and(|r| !r.is_empty() && r.iter().all(|r| r.mode != Mode::Code))
    }

    /// Read `text` with the lexer, if one still goes along.
    fn read(&mut self, language: &str, text: &str) {
        self.readings = self.readings.take().and_then(|readings| {
            let chars: Vec<char> = text.chars().collect();
            let (next, _) =
                lexical::line(lexical::rules(language)?, &chars, &readings, [false; 3])?;
            Some(next)
        });
    }
}

/// Whether how deep the line stands depends on the tab size: a tab after a
/// space, or other blanks than those of the indented lines around it.
fn mixes(text: &str, blanks: usize, around: Blank) -> bool {
    let mut space = false;
    for c in text.chars().take(blanks) {
        match c {
            ' ' => space = true,
            _ if space => return true,
            _ => {}
        }
    }
    match around {
        Blank::None => false,
        Blank::Space => !text.starts_with(' '),
        Blank::Tab => !text.starts_with('\t'),
    }
}

impl ScanProvider for Indents {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, _language: &str) -> bool {
        true
    }

    fn marks_active(&self, cx: &ScanContext) -> bool {
        cx.bool("active_scope", false)
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("python", SAMPLE))
    }

    fn initial(&self, cx: &ScanContext) -> ScanState {
        Place {
            readings: lexical::rules(cx.language).map(|_| vec![Reading::start()]),
            ..Place::default()
        }
        .encode()
        .unwrap_or_default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let mut place = Place::decode(state).ok_or(Unresolved)?;
        let in_text = place.in_text();
        place.read(cx.language, line.text);
        let found = indentation(line.text.chars(), cx.tab_size);
        let mut mixed = false;
        let (guides, whitespace) = match found {
            // A line of a longer text or comment, or a directive, stands
            // where it likes: it opens and closes nothing, and only the
            // guides left of it are drawn.
            Some((column, whitespace))
                if in_text || (DIRECTIVES.contains(&cx.language) && is_directive(line.text)) =>
            {
                let mut guides = place.columns[..place.columns.len().saturating_sub(1)].to_vec();
                guides.retain(|c| u32::from(*c) < column);
                (guides, whitespace)
            }
            Some((column, whitespace)) => {
                if column > MAX_COLUMN {
                    return Err(Unresolved);
                }
                let column = column as u16;
                while place.columns.last().is_some_and(|top| *top >= column) {
                    place.columns.pop();
                }
                if place.columns.last().is_none_or(|top| *top == 0) {
                    // The outermost indented line says what is used here.
                    place.blank = Blank::None;
                }
                mixed = mixes(line.text, whitespace, place.blank);
                if place.blank == Blank::None && column > 0 {
                    place.blank = if line.text.starts_with('\t') {
                        Blank::Tab
                    } else {
                        Blank::Space
                    };
                }
                let guides = place.columns.clone();
                if guides.len() >= MAX_LEVELS {
                    return Err(Unresolved);
                }
                place.columns.push(column);
                (guides, whitespace)
            }
            // Blank: the guides of the line before (all but its own column).
            None => {
                let guides = place.columns[..place.columns.len().saturating_sub(1)].to_vec();
                (guides, line.text.chars().count())
            }
        };
        *state = place.encode()?;
        let Some(out) = out else {
            return Ok(());
        };
        if mixed && cx.bool("mixed", false) {
            out.push(ComputedDecoration {
                range: line.start..line.start + whitespace,
                kind: ComputedKind::MixedIndentation,
            });
        }
        let band = cx.text("style").as_deref() == Some("band");
        let opacity = if band {
            u8::try_from(cx.integer("opacity", 40).clamp(10, 100)).unwrap_or(100)
        } else {
            100
        };
        for (level, column) in guides.into_iter().enumerate() {
            let Some(role) = RoleRef::cycling(ROLE, level) else {
                continue;
            };
            out.push(ComputedDecoration {
                range: line.start..line.start + whitespace,
                kind: ComputedKind::Guide {
                    column: u32::from(column),
                    level: u16::try_from(level).unwrap_or(u16::MAX),
                    role,
                    active: false,
                    style: if band {
                        GuideStyle::Band
                    } else {
                        GuideStyle::Line
                    },
                    opacity,
                },
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    /// Each line's guides as `column:role`, joined by spaces, and `!` for
    /// mixed indentation.
    fn guides(text: &str, tab_size: u32) -> Vec<String> {
        guides_in("python", text, tab_size)
    }

    fn guides_in(language: &str, text: &str, tab_size: u32) -> Vec<String> {
        let settings = |key: &str| (key == "mixed").then_some(SettingValue::Bool(true));
        let cx = ScanContext {
            language,
            tab_size,
            comments: Default::default(),
            settings: &settings,
        };
        let mut state = Indents.initial(&cx);
        let mut lines = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            let mut out = Vec::new();
            Indents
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
            lines.push(
                out.iter()
                    .map(|d| match d.kind {
                        ComputedKind::Guide { column, role, .. } => {
                            format!("{column}:{}", role.index)
                        }
                        ComputedKind::MixedIndentation => "!".to_owned(),
                        other => panic!("{other:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        lines
    }

    #[test]
    fn spaces_tabs_and_mixed_give_the_same_columns() {
        let spaces = "a\n    b\n        c\n    d\ne";
        let tabs = "a\n\tb\n\t\tc\n\td\ne";
        let mixed = "a\n  \tb\n    \t c\n\td\ne";
        let want = ["", "0:1", "0:1 4:2", "0:1", ""];
        let marked = ["", "! 0:1", "! 0:1 4:2", "0:1", ""];
        assert_eq!(guides(spaces, 4), want);
        assert_eq!(guides(tabs, 4), want);
        // `  \t` is column 4; `    \t ` is column 9: its guides are at 0 and 4.
        assert_eq!(guides(mixed, 4), marked);
        assert_eq!(guides(tabs, 2)[2], "0:1 2:2");
    }

    #[test]
    fn irregular_indentation_and_blank_lines() {
        let text = "a\n   b\n\n   c\n     d\n\n x\ny";
        assert_eq!(
            guides(text, 4),
            ["", "0:1", "0:1", "0:1", "0:1 3:2", "0:1 3:2", "0:1", ""]
        );
    }

    #[test]
    fn text_and_comments_disturb_no_guide() {
        let python = "def f():\n    t = \"\"\"\none\n          two\n    \"\"\"\n    if t:\n        return t\n";
        assert_eq!(
            guides(python, 4),
            ["", "0:1", "", "0:1", "0:1", "0:1", "0:1 4:2", "0:1 4:2"]
        );
        // The same text where nothing is known of its language.
        assert_eq!(guides_in("text", python, 4)[3], "0:1");
        assert_eq!(guides_in("text", python, 4)[4], "0:1");
        let c = "void f() {\n    /* one\n     * two\n     */\n    if (x) {\n#ifdef A\n        a();\n#endif\n    }\n}";
        assert_eq!(
            guides_in("c", c, 4),
            ["", "0:1", "0:1", "0:1", "0:1", "", "0:1 4:2", "", "0:1", ""]
        );
        // `#` begins a comment in Python: an ordinary line.
        assert_eq!(guides("a\n  b\n# c\n  d", 4)[3], "0:1");
    }

    #[test]
    fn blanks_that_depend_on_the_tab_size_are_marked() {
        let marks = |text: &str| -> Vec<usize> {
            guides_in("rust", text, 4)
                .iter()
                .enumerate()
                .filter(|(_, g)| g.starts_with('!'))
                .map(|(n, _)| n)
                .collect()
        };
        // Tabs inside a block of spaces, and the other way round.
        assert_eq!(marks("a {\n    b {\n\t\tc\n    }\n}"), [2]);
        assert_eq!(marks("a {\n\tb {\n        c\n\t}\n}"), [2]);
        // A tab after spaces always.
        assert_eq!(marks("a {\n  \tb\n}"), [1]);
        // Spaces after tabs align; each part of a file may use its own.
        assert_eq!(marks("a {\n\tb(c,\n\t  d)\n}\ne {\n    f\n}"), [0usize; 0]);
        // Text in quotes is not indentation.
        assert_eq!(marks("a {\n    b(\"\n\t\tc\n  \td\");\n}"), [0usize; 0]);
    }

    #[test]
    fn a_lexer_that_gives_up_leaves_the_indentation() {
        // More readings than the lexer follows on one line.
        let forks = "x = a) /b/ (c) /d/ (e) /f/ (g) /h/ (i) /j/ (k) /l/ 1;";
        let text = format!("{{\n  {forks}\n  {forks}\n    y\n}}");
        let got = guides_in("javascript", &text, 4);
        assert_eq!(got, ["", "0:1", "0:1", "0:1 2:2", ""]);
        let none = Place {
            columns: vec![0, 2],
            blank: Blank::Space,
            readings: None,
        };
        let read = Place::decode(&none.encode().unwrap()).unwrap();
        assert!(read.readings.is_none() && !read.in_text());
        assert_eq!((read.columns, read.blank), (vec![0, 2], Blank::Space));
    }

    #[test]
    fn too_deep_is_unresolved() {
        let cx = ScanContext {
            language: "python",
            tab_size: 4,
            comments: Default::default(),
            settings: &|_| None,
        };
        let mut state = Indents.initial(&cx);
        for n in 0..=MAX_LEVELS {
            let text = format!("{}x", " ".repeat(n));
            let result = Indents.scan(
                &cx,
                Line {
                    number: n,
                    text: &text,
                    start: 0,
                },
                &mut state,
                None,
            );
            assert_eq!(result.is_err(), n == MAX_LEVELS, "line {n}");
        }
    }
}
