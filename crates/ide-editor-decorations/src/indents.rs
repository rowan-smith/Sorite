//! Rainbow Indents (`sorite.rainbow-indents/indents`): indentation guides
//! in the `editor.indentNesting` role of their level.
//!
//! Indentation is measured in visual columns (a tab moves to the next
//! multiple of the document's tab size), so spaces, tabs and mixed
//! indentation give the same guides. The state is the stack of
//! indentation columns of the enclosing lines: a line's guides are drawn
//! at the columns of the lines that enclose it, so irregular indentation
//! needs no guessed indent unit. A blank line shows the guides of the
//! line before it. The host marks the run through the caret as active.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, GuideStyle, Line, MAX_STATE_BYTES, RoleRef, ScanContext,
    ScanProvider, ScanState, Unresolved,
};

pub const ID: &str = "sorite.rainbow-indents/indents";
const ROLE: &str = "editor.indentNesting";
/// Most enclosing levels the state tracks (two bytes each).
pub const MAX_LEVELS: usize = MAX_STATE_BYTES / 2;
/// Indentation columns past this are unresolved.
const MAX_COLUMN: u32 = u16::MAX as u32;

const SAMPLE: &str =
    "def main():\n    for row in rows:\n        if row:\n            print(row)\n\n    return 0\n";

#[derive(Debug, Default)]
pub struct Indents;

fn decode(state: &ScanState) -> Vec<u16> {
    state
        .bytes()
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect()
}

fn encode(stack: &[u16]) -> Result<ScanState, Unresolved> {
    ScanState::new(stack.iter().flat_map(|c| c.to_le_bytes()).collect())
}

/// The visual column after the leading whitespace and its length in
/// chars, or `None` for a blank line.
fn indentation(text: &str, tab_size: u32) -> Option<(u32, usize)> {
    let tab = tab_size.max(1);
    let mut column = 0u32;
    for (n, c) in text.chars().enumerate() {
        match c {
            ' ' => column = column.saturating_add(1),
            '\t' => column = (column / tab).saturating_add(1).saturating_mul(tab),
            _ => return Some((column, n)),
        }
    }
    None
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

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        ScanState::default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let mut stack = decode(state);
        let (guides, whitespace) = match indentation(line.text, cx.tab_size) {
            Some((column, whitespace)) => {
                if column > MAX_COLUMN {
                    return Err(Unresolved);
                }
                let column = column as u16;
                while stack.last().is_some_and(|top| *top >= column) {
                    stack.pop();
                }
                let guides = stack.clone();
                if stack.len() >= MAX_LEVELS {
                    return Err(Unresolved);
                }
                stack.push(column);
                *state = encode(&stack)?;
                (guides, whitespace)
            }
            // Blank: the guides of the line before (all but its own column).
            None => {
                let guides = stack[..stack.len().saturating_sub(1)].to_vec();
                (guides, line.text.chars().count())
            }
        };
        let Some(out) = out else {
            return Ok(());
        };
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

    /// Each line's guides as `column:role`, joined by spaces.
    fn guides(text: &str, tab_size: u32) -> Vec<String> {
        let settings = |_: &str| None::<SettingValue>;
        let cx = ScanContext {
            language: "python",
            tab_size,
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
        assert_eq!(guides(spaces, 4), want);
        assert_eq!(guides(tabs, 4), want);
        // `  \t` is column 4; `    \t ` is column 9: its guides are at 0 and 4.
        assert_eq!(guides(mixed, 4), want);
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
    fn too_deep_is_unresolved() {
        let cx = ScanContext {
            language: "python",
            tab_size: 4,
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
