//! Records of separated values (CSV, TSV and their like, RFC 4180), read a
//! line at a time. The one reader of the colours in the editor and of the
//! tables in tool windows (P4E-052, P4E-007).
//!
//! A field that begins with `"` goes on to the next lone `"`, over line
//! ends and separators; `""` in it is one quote. Everything else is text as
//! it stands: blanks are kept and nothing begins a comment. What breaks
//! these rules is still read, and named as a [`Flaw`].

use std::borrow::Cow;
use std::ops::Range;

use ropey::Rope;

/// The separators that [`detect`] knows, the likeliest first.
pub const SEPARATORS: [char; 4] = [',', ';', '\t', '|'];

/// The separator of a file by its first line: the one that stands there
/// most often outside quotes.
pub fn detect(line: &str) -> Option<char> {
    let mut counts = [0_usize; SEPARATORS.len()];
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && let Some(i) = SEPARATORS.iter().position(|s| *s == c) {
            counts[i] += 1;
        }
    }
    let most = *counts.iter().max()?;
    let first = counts.iter().position(|n| *n == most)?;
    (most > 0).then_some(SEPARATORS[first])
}

/// Where in a record a line begins. The default is a new record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Place {
    /// The column of the field that goes on, from 0.
    pub column: u32,
    /// A field in quotes goes on. Else a record begins.
    pub quoted: bool,
}

/// What is wrong with a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flaw {
    /// Text between the closing quote and the separator.
    AfterQuote,
    /// A quote in a field that does not begin with one.
    LoneQuote,
}

/// A field, or the part of it that stands on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// From 0.
    pub column: u32,
    /// Characters of the line, with the quotes and without the separator.
    pub range: Range<usize>,
    /// It begins on this line.
    pub begins: bool,
    /// It ends on this line.
    pub ends: bool,
    /// The character of the line that is wrong, and how.
    pub flaw: Option<(usize, Flaw)>,
}

/// Read one line, without its line end, from `place` on. Gives the place at
/// the start of the next line, and the number of fields when the record
/// ends here. An empty line between records is none.
pub fn scan(
    line: &str,
    separator: char,
    place: Place,
    mut field: impl FnMut(Field),
) -> (Place, Option<u32>) {
    if line.is_empty() && !place.quoted {
        return (Place::default(), None);
    }
    let mut chars = line.chars().enumerate().peekable();
    let mut column = place.column;
    let mut quoted = place.quoted;
    let mut now = Field {
        column,
        range: 0..0,
        begins: !quoted,
        ends: false,
        flaw: None,
    };
    // The field had quotes, and they are closed.
    let mut closed = false;
    let mut end = 0;
    while let Some((at, c)) = chars.next() {
        end = at + 1;
        if quoted {
            if c == '"' {
                if chars.next_if(|(_, next)| *next == '"').is_some() {
                    end += 1;
                } else {
                    quoted = false;
                    closed = true;
                }
            }
        } else if c == separator {
            now.range.end = at;
            now.ends = true;
            field(now);
            column = column.saturating_add(1);
            closed = false;
            now = Field {
                column,
                range: at + 1..at + 1,
                begins: true,
                ends: false,
                flaw: None,
            };
        } else if closed {
            now.flaw.get_or_insert((at, Flaw::AfterQuote));
        } else if c == '"' {
            if now.begins && at == now.range.start {
                quoted = true;
            } else {
                now.flaw.get_or_insert((at, Flaw::LoneQuote));
            }
        }
    }
    now.range.end = end;
    now.ends = !quoted;
    field(now);
    if quoted {
        let quoted = true;
        (Place { column, quoted }, None)
    } else {
        (Place::default(), Some(column.saturating_add(1)))
    }
}

/// What a whole field says: without its quotes.
pub fn value(written: &str) -> Cow<'_, str> {
    let Some(inner) = written.strip_prefix('"') else {
        return Cow::Borrowed(written);
    };
    if let Some(plain) = inner.strip_suffix('"')
        && !plain.contains('"')
    {
        return Cow::Borrowed(plain);
    }
    // Up to the closing quote, and what follows it as it stands.
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            out.push(c);
        } else if chars.next_if_eq(&'"').is_some() {
            out.push('"');
        } else {
            out.extend(chars.by_ref());
        }
    }
    Cow::Owned(out)
}

/// How a value is written so that it is read back: in quotes only where it
/// needs them.
pub fn written(value: &str, separator: char) -> Cow<'_, str> {
    if value.contains([separator, '"', '\n', '\r']) {
        Cow::Owned(format!("\"{}\"", value.replace('"', "\"\"")))
    } else {
        Cow::Borrowed(value)
    }
}

/// The fields of one record, as bytes of its text, with their quotes.
pub fn fields(record: &str, separator: char) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut place = Place::default();
    let mut from = 0;
    for line in record.split('\n') {
        // Where the characters of the line begin; the fields come in order.
        let mut bytes = line.char_indices().map(|(i, _)| i).chain([line.len()]);
        let (mut at, mut byte) = (0, bytes.next().unwrap_or(0));
        let mut byte_of = |char: usize| {
            while at < char {
                at += 1;
                byte = bytes.next().unwrap_or(line.len());
            }
            from + byte
        };
        let (next, _) = scan(line, separator, place, |f| {
            let (start, end) = (byte_of(f.range.start), byte_of(f.range.end));
            match out.last_mut() {
                Some(last) if !f.begins => last.end = end,
                _ => out.push(start..end),
            }
        });
        place = next;
        from += line.len() + 1;
    }
    out
}

/// A line of the editor without what ends it.
pub fn without_break(line: &str) -> &str {
    const BREAKS: [char; 7] = [
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix(BREAKS))
        .unwrap_or(line)
}

/// A record of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// Bytes of the text, without the last line end.
    pub start: u32,
    pub end: u32,
    pub fields: u32,
}

/// What is wrong in a file of records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mistake {
    /// The record does not have as many fields as the first one.
    Fields {
        has: u32,
        wants: u32,
    },
    Quote(Flaw),
    /// The quote is never closed: what follows it is all one field.
    Unclosed,
}

/// Most records of an [`Index`].
pub const MAX_RECORDS: usize = 2_000_000;
/// Most mistakes of an [`Index`].
pub const MAX_MISTAKES: usize = 1_000;

/// Where the records of a text stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub separator: char,
    /// In the order of the text. The first may be a header.
    pub records: Vec<Record>,
    /// There were more than [`MAX_RECORDS`].
    pub cut_off: bool,
    /// The byte each stands at, in the order of the text.
    pub mistakes: Vec<(u32, Mistake)>,
    /// With those past [`MAX_MISTAKES`].
    pub mistake_count: usize,
}

impl Index {
    /// Read a text by its lines, as the editor has them. The first line with
    /// text decides the separator when it is not given. None once `go_on`
    /// says no, or for a text of 4 GiB.
    pub fn read(text: &Rope, separator: Option<char>, go_on: &dyn Fn() -> bool) -> Option<Index> {
        let mut index = Index {
            separator: separator.unwrap_or(','),
            records: Vec::new(),
            cut_off: false,
            mistakes: Vec::new(),
            mistake_count: 0,
        };
        let mut decided = separator.is_some();
        let mut place = Place::default();
        // Of the record and of the field in quotes that are open.
        let (mut start, mut opened) = (0_u32, 0_u32);
        let (mut at, mut last_end) = (0_u32, 0_u32);
        for (number, line) in text.lines().enumerate() {
            if number.is_multiple_of(4096) && !go_on() {
                return None;
            }
            let whole: Cow<'_, str> = line.into();
            let line = without_break(&whole);
            let end = at.checked_add(u32::try_from(line.len()).ok()?)?;
            let next = at.checked_add(u32::try_from(whole.len()).ok()?)?;
            if !place.quoted {
                start = at;
            }
            if !decided && !line.is_empty() {
                decided = true;
                index.separator = detect(line).unwrap_or(',');
            }
            let mut flaws: Vec<(usize, Flaw)> = Vec::new();
            let mut last = 0;
            let (after, ended) = scan(line, index.separator, place, |f| {
                flaws.extend(f.flaw);
                if f.begins {
                    last = f.range.start;
                }
            });
            let byte = |char: usize| {
                let found = line.char_indices().nth(char);
                at + found.map_or(line.len(), |(i, _)| i) as u32
            };
            for (char, flaw) in flaws {
                index.mistake(byte(char), Mistake::Quote(flaw));
            }
            if after.quoted && !(place.quoted && after.column == place.column) {
                opened = byte(last);
            }
            if let Some(has) = ended {
                let wants = index.records.first().map_or(has, |r| r.fields);
                if has != wants {
                    index.mistake(start, Mistake::Fields { has, wants });
                }
                if !index.push(start, end, has) {
                    return Some(index);
                }
            }
            place = after;
            at = next;
            last_end = end;
        }
        if place.quoted {
            index.mistake(opened, Mistake::Unclosed);
            index.push(start, last_end, place.column + 1);
        }
        index.mistakes.sort_by_key(|(at, _)| *at);
        Some(index)
    }

    fn push(&mut self, start: u32, end: u32, fields: u32) -> bool {
        if self.records.len() == MAX_RECORDS {
            self.cut_off = true;
            return false;
        }
        self.records.push(Record { start, end, fields });
        true
    }

    fn mistake(&mut self, at: u32, what: Mistake) {
        self.mistake_count += 1;
        if self.mistakes.len() < MAX_MISTAKES {
            self.mistakes.push((at, what));
        }
    }

    /// The record that byte `at` stands in or right after.
    pub fn record_at(&self, at: u32) -> Option<usize> {
        let after = self.records.partition_point(|r| r.start <= at);
        let i = after.checked_sub(1)?;
        (at <= self.records[i].end).then_some(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Flaws = Vec<(usize, usize, Flaw)>;

    /// Each record as its values, and the flaws by line and character.
    fn read(text: &str, separator: char) -> (Vec<Vec<String>>, Flaws) {
        let (mut records, mut flaws) = (vec![Vec::<String>::new()], Vec::new());
        let mut place = Place::default();
        let mut open = String::new();
        for (number, line) in text.split('\n').enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let (next, ended) = scan(line, separator, place, |f| {
                let part: String = chars[f.range.clone()].iter().collect();
                if !f.begins {
                    open.push('\n');
                }
                open.push_str(&part);
                if let Some((at, flaw)) = f.flaw {
                    flaws.push((number, at, flaw));
                }
                if f.ends {
                    let record = records.last_mut().unwrap();
                    assert_eq!(record.len(), f.column as usize);
                    record.push(value(&std::mem::take(&mut open)).into_owned());
                }
            });
            place = next;
            if let Some(count) = ended {
                assert_eq!(records.last().unwrap().len(), count as usize);
                records.push(Vec::new());
            }
        }
        records.pop();
        (records, flaws)
    }

    #[test]
    fn records_are_read_as_the_standard_says() {
        let text = "a,b,c\n1,,\" x\"\"y, z\"\n\n\"two\nlines\n\",é𝄞,\n";
        let (records, flaws) = read(text, ',');
        assert_eq!(
            records,
            [
                vec!["a", "b", "c"],
                vec!["1", "", " x\"y, z"],
                vec!["two\nlines\n", "é𝄞", ""],
            ]
        );
        assert!(flaws.is_empty());
        let (records, _) = read("a;b,c\t\"\";d", ';');
        assert_eq!(records, [vec!["a", "b,c\t\"\"", "d"]]);
    }

    #[test]
    fn what_is_wrong_is_read_and_named() {
        let (records, flaws) = read("5\" pipe,\"a\"b,c\n x \"y\",\"\"\"\",\"\"", ',');
        assert_eq!(
            records,
            [vec!["5\" pipe", "ab", "c"], vec![" x \"y\"", "\"", ""]]
        );
        assert_eq!(
            flaws,
            [
                (0, 1, Flaw::LoneQuote),
                (0, 11, Flaw::AfterQuote),
                (1, 3, Flaw::LoneQuote)
            ]
        );
        // A quote that is never closed takes the rest.
        let mut place = Place::default();
        for line in ["a,\"b", "c,d", ""] {
            let (next, ended) = scan(line, ',', place, |_| ());
            assert_eq!(ended, None);
            place = next;
        }
        assert_eq!((place.column, place.quoted), (1, true));
    }

    #[test]
    fn the_separator_is_the_one_that_stands_there_most() {
        for (line, is) in [
            ("a,b;c,d", Some(',')),
            ("\"a,b,c\";\"d\"", Some(';')),
            ("a\tb", Some('\t')),
            ("a|b|c,d", Some('|')),
            ("name", None),
            ("", None),
        ] {
            assert_eq!(detect(line), is, "{line}");
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        for text in [
            "", "a", " a ", "a,b", "\"", "a\"b", "\"\"", "x\ny", ",", "é;",
        ] {
            for separator in SEPARATORS {
                let line = format!("{0}{separator}{0}", written(text, separator));
                let (records, flaws) = read(&line, separator);
                assert_eq!(records, [vec![text, text]], "{line:?}");
                assert!(flaws.is_empty());
            }
        }
    }

    fn index(text: &str) -> Index {
        Index::read(&Rope::from_str(text), None, &|| true).unwrap()
    }

    #[test]
    fn an_index_finds_the_records_and_what_is_wrong() {
        let text = "é;b\n\n\"x\ny\";2\n1\n𝄞 \"a;\"b\"c;3\n4;\"open\n5;6\n";
        let index = index(text);
        assert_eq!(index.separator, ';');
        let said: Vec<&str> = index
            .records
            .iter()
            .map(|r| &text[r.start as usize..r.end as usize])
            .collect();
        assert_eq!(
            said,
            [
                "é;b",
                "\"x\ny\";2",
                "1",
                "𝄞 \"a;\"b\"c;3",
                "4;\"open\n5;6\n"
            ]
        );
        let wrong: Vec<(&str, Mistake)> = index
            .mistakes
            .iter()
            .map(|(at, m)| (text[*at as usize..].split('\n').next().unwrap(), *m))
            .collect();
        assert_eq!(
            wrong,
            [
                ("1", Mistake::Fields { has: 1, wants: 2 }),
                ("𝄞 \"a;\"b\"c;3", Mistake::Fields { has: 3, wants: 2 }),
                ("\"a;\"b\"c;3", Mistake::Quote(Flaw::LoneQuote)),
                ("c;3", Mistake::Quote(Flaw::AfterQuote)),
                ("\"open", Mistake::Unclosed),
            ]
        );
        let at = |what: &str| index.record_at(text.find(what).unwrap() as u32);
        assert_eq!(at("y\""), Some(1));
        assert_eq!(at("3\n"), Some(3));
        assert_eq!(index.record_at(text.find("\n\"x").unwrap() as u32), None);
        assert_eq!(index.record_at(text.len() as u32), Some(4));
        let record = index.records[1];
        let record = &text[record.start as usize..record.end as usize];
        let found = fields(record, ';').into_iter();
        let found: Vec<&str> = found.map(|f| &record[f]).collect();
        assert_eq!(found, ["\"x\ny\"", "2"]);
        assert_eq!(fields("é,,𝄞", ','), [0..2, 3..3, 4..8]);
        // The editor ends a line at other characters too.
        let text = "a,b\u{2028}1,\"2\u{2028}3\"\n";
        let index = Index::read(&Rope::from_str(text), None, &|| true).unwrap();
        assert!(index.mistakes.is_empty());
        let last = index.records[1];
        assert_eq!(
            &text[last.start as usize..last.end as usize],
            "1,\"2\u{2028}3\""
        );
    }

    #[test]
    fn an_index_stops_when_told() {
        assert!(Index::read(&Rope::from_str("a"), None, &|| false).is_none());
        let empty = index("");
        assert!(empty.records.is_empty() && empty.mistakes.is_empty());
    }
}
