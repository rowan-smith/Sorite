//! Rainbow CSV (`sorite.rainbow-csv/columns`, P4E-052): the fields of CSV
//! and TSV files in the colour of their column, with the records that have
//! too few or too many fields, and wrong quotes, in the error colour.
//!
//! State: the separator, which the first line decides unless the person
//! did, the number of fields of the first record, and where in a record the
//! line begins.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, RoleRef, ScanContext, ScanProvider, ScanState,
    Unresolved,
};
use ide_text::delimited::{self, Place};

pub const ID: &str = "sorite.rainbow-csv/columns";
/// The colours that brackets have by their level.
const ROLE: &str = "editor.bracketNesting";

const SAMPLE: &str = "day,city,guests,note\n2026-07-01,Porto,14,\"late, by train\"\n2026-07-02,Brno,9,\n2026-07-03,Lyon,21,\"asks for \"\"the blue room\"\"\"\n2026-07-04,Turku,3\n";

#[derive(Debug, Default)]
pub struct Columns;

#[derive(Debug, Default, Clone, Copy)]
struct State {
    /// None before the first record.
    separator: Option<char>,
    /// Fields of the first record; 0 before it has ended.
    fields: u32,
    place: Place,
}

impl State {
    fn read(state: &ScanState) -> Option<Self> {
        let bytes = state.bytes();
        let number = |i: usize| Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
        let separator = match number(0)? {
            0 => None,
            n => Some(char::from_u32(n)?),
        };
        Some(Self {
            separator,
            fields: number(4)?,
            place: Place {
                column: number(8)?,
                quoted: *bytes.get(12)? == 1,
            },
        })
    }

    fn write(self) -> Result<ScanState, Unresolved> {
        let mut bytes = Vec::with_capacity(13);
        bytes.extend(self.separator.map_or(0, u32::from).to_le_bytes());
        bytes.extend(self.fields.to_le_bytes());
        bytes.extend(self.place.column.to_le_bytes());
        bytes.push(u8::from(self.place.quoted));
        ScanState::new(bytes)
    }
}

/// The separator that the person chose, or that the kind of file has.
fn chosen(cx: &ScanContext) -> Option<char> {
    match cx.text("separator").as_deref() {
        Some("comma") => Some(','),
        Some("semicolon") => Some(';'),
        Some("tab") => Some('\t'),
        Some("pipe") => Some('|'),
        _ => (cx.language == "tsv").then_some('\t'),
    }
}

impl ScanProvider for Columns {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        matches!(language, "csv" | "tsv")
    }

    fn state_settings(&self) -> &[&str] {
        &["separator"]
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("csv", SAMPLE))
    }

    fn initial(&self, cx: &ScanContext) -> ScanState {
        let separator = chosen(cx);
        let state = State {
            separator,
            ..State::default()
        };
        state.write().unwrap_or_default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let mut now = State::read(state).ok_or(Unresolved)?;
        // The host takes off the usual line ends only.
        let text = delimited::without_break(line.text);
        if text.is_empty() && !now.place.quoted {
            return Ok(());
        }
        let separator = *now
            .separator
            .get_or_insert_with(|| delimited::detect(text).unwrap_or(','));
        let mut fields = Vec::new();
        let (place, ended) = delimited::scan(text, separator, now.place, |f| {
            if out.is_some() {
                fields.push(f);
            }
        });
        now.place = place;
        let first = now.fields == 0;
        if first {
            now.fields = ended.unwrap_or(0);
        }
        *state = now.write()?;
        let Some(out) = out else { return Ok(()) };
        let mistakes = cx.bool("mistakes", true);
        // Fewer fields than the first record: its last one says so.
        let short = !first && ended.is_some_and(|n| n < now.fields);
        for f in fields {
            let last = ended == Some(f.column + 1);
            let wrong = f.flaw.is_some() || !first && f.column >= now.fields || short && last;
            // A field without text has only its separator to show.
            let from = if f.range.is_empty() && f.range.start > 0 && wrong {
                f.range.start - 1
            } else {
                f.range.start
            };
            if from == f.range.end {
                continue;
            }
            let kind = if wrong && mistakes {
                ComputedKind::Error
            } else {
                match RoleRef::cycling(ROLE, f.column as usize) {
                    Some(role) => ComputedKind::Foreground(role),
                    None => continue,
                }
            };
            out.push(ComputedDecoration {
                range: line.start + from..line.start + f.range.end,
                kind,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    /// Each marked text with its colour, `E` for a mistake.
    fn marks(language: &str, text: &str, set: &[(&str, SettingValue)]) -> Vec<(String, String)> {
        let settings = |key: &str| {
            let found = set.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| v.clone())
        };
        let cx = ScanContext {
            language,
            tab_size: 4,
            comments: Default::default(),
            settings: &settings,
        };
        let mut state = Columns.initial(&cx);
        let mut out = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            let text = line;
            let line = Line {
                number,
                text,
                start,
            };
            // The state is the same whether or not anything is drawn.
            let mut dry = state.clone();
            Columns.scan(&cx, line, &mut dry, None).unwrap();
            Columns.scan(&cx, line, &mut state, Some(&mut out)).unwrap();
            assert_eq!(state, dry);
            start += text.chars().count() + 1;
        }
        let chars: Vec<char> = text.chars().collect();
        out.into_iter()
            .map(|d| {
                let name = match d.kind {
                    ComputedKind::Foreground(r) => r.index.to_string(),
                    ComputedKind::Error => "E".into(),
                    other => panic!("{other:?}"),
                };
                (chars[d.range].iter().collect(), name)
            })
            .collect()
    }

    fn colours(text: &str) -> String {
        let marks = marks("csv", text, &[]);
        marks.into_iter().map(|(_, n)| n).collect()
    }

    #[test]
    fn a_field_has_the_colour_of_its_column() {
        assert_eq!(colours("a,b,c\n1,2,3"), "123123");
        assert_eq!(colours("a;b\n1,5;2"), "1212");
        // Seven columns: the six colours begin again.
        assert_eq!(colours("a,b,c,d,e,f,g"), "1234561");
        // An empty field has nothing to colour, and keeps its place.
        assert_eq!(colours("a,b,c\n,,3"), "1233");
        let text = "a,b\n\"x, y\nz\",é𝄞";
        let wanted = [
            ("a", "1"),
            ("b", "2"),
            ("\"x, y", "1"),
            ("z\"", "1"),
            ("é𝄞", "2"),
        ];
        let wanted = wanted.map(|(a, b)| (a.to_owned(), b.to_owned()));
        assert_eq!(marks("csv", text, &[]), wanted);
    }

    #[test]
    fn records_that_do_not_fit_are_marked() {
        assert_eq!(colours("a,b\n1\n1,2,3\n\n1,2"), "12E12E12");
        // The last field of a short record is empty: its separator shows it.
        let short = marks("csv", "a,b,c\n1,", &[]);
        assert_eq!(short.last().unwrap(), &(",".to_owned(), "E".to_owned()));
        assert_eq!(colours("a,b\n\"x\"y,5\" z"), "12EE");
        // A line can end with a separator of lines, and it is no text.
        assert_eq!(colours("a,b\n1,\"2\"\u{2028}"), "1212");
        let off = [("mistakes", SettingValue::Bool(false))];
        let off: String = marks("csv", "a,b\n1\n1,2,3", &off)
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        assert_eq!(off, "121123");
    }

    #[test]
    fn the_separator_is_the_files_or_the_persons() {
        assert_eq!(marks("tsv", "a,b\tc", &[]).len(), 2);
        let pipe = [("separator", SettingValue::Text("pipe".into()))];
        assert_eq!(marks("tsv", "a,b\tc|d", &pipe).len(), 2);
        // Blank lines first do not decide it.
        assert_eq!(colours("\n\na|b\n1,0|2"), "1212");
    }
}
