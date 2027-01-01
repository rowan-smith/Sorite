//! A CSV text as a table: which records it shows, in which order.

use std::cmp::Ordering;

use ide_text::Rope;
use ide_text::delimited::{self, Index, Record};

/// Most columns of a table.
pub const MAX_COLUMNS: usize = 1_000;

/// Which records, and in which order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    /// None: the first line decides.
    pub separator: Option<char>,
    /// The column that orders the records, and whether the last come first.
    pub order: Option<(usize, bool)>,
    /// Only records with a field that has this, whatever the case.
    pub filter: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub index: Index,
    /// Of the widest record, within [`MAX_COLUMNS`].
    pub columns: usize,
    /// The first record, when it has the names of the columns.
    pub names: Option<Vec<String>>,
    /// The records shown, by their place in the index.
    pub rows: Vec<u32>,
    /// The widest field of each column among the first rows, in characters.
    pub widths: Vec<usize>,
}

/// The names of the columns, when a first record looks like them: every
/// field has text, and none is a number.
pub fn names(record: &str, separator: char) -> Option<Vec<String>> {
    let names = values(record, separator);
    let named = |n: &String| !n.trim().is_empty() && number(n).is_none();
    names.iter().all(named).then_some(names)
}

/// Where the fields of a record begin, and what they say.
pub fn places(record: &str, separator: char) -> Vec<(usize, String)> {
    delimited::fields(record, separator)
        .into_iter()
        .map(|f| (f.start, delimited::value(&record[f]).into_owned()))
        .collect()
}

/// What the fields of a record say.
pub fn values(record: &str, separator: char) -> Vec<String> {
    let fields = places(record, separator).into_iter();
    fields.map(|(_, value)| value).collect()
}

/// A number as a CSV file writes it. Words such as `inf` are not.
fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = text.trim_start_matches(['-', '+']);
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    text.parse().ok()
}

/// Numbers by their size, then texts, then empty fields.
enum Key {
    Number(f64),
    Text(String),
    Empty,
}

impl Key {
    fn of(value: &str) -> Self {
        match number(value) {
            Some(n) => Self::Number(n),
            None if value.trim().is_empty() => Self::Empty,
            None => Self::Text(value.to_lowercase()),
        }
    }

    /// Empty fields come last either way.
    fn compare(&self, other: &Self, down: bool) -> Ordering {
        let turn = |o: Ordering| if down { o.reverse() } else { o };
        match (self, other) {
            (Self::Empty, Self::Empty) => Ordering::Equal,
            (Self::Empty, _) => Ordering::Greater,
            (_, Self::Empty) => Ordering::Less,
            (Self::Number(a), Self::Number(b)) => turn(a.total_cmp(b)),
            (Self::Text(a), Self::Text(b)) => turn(a.cmp(b)),
            (Self::Number(_), Self::Text(_)) => turn(Ordering::Less),
            (Self::Text(_), Self::Number(_)) => turn(Ordering::Greater),
        }
    }
}

impl Table {
    /// Read a text and choose its rows.
    ///
    /// # Errors
    ///
    /// When there is no record in it.
    pub fn read(text: &str, view: &View) -> Result<Self, String> {
        let index = Index::read(&Rope::from_str(text), view.separator, &|| true)
            .filter(|i| !i.records.is_empty())
            .ok_or("There is no table in the text.")?;
        let separator = index.separator;
        let own = |r: &Record| &text[r.start as usize..r.end as usize];
        let names = names(own(&index.records[0]), separator);
        let most = index.records.iter().map(|r| r.fields).max();
        let columns = (most.unwrap_or(0) as usize).min(MAX_COLUMNS);
        let from = u32::from(names.is_some());
        let mut rows: Vec<u32> = (from..index.records.len() as u32).collect();
        let filter = view.filter.to_lowercase();
        if !filter.is_empty() {
            rows.retain(|r| {
                let record = own(&index.records[*r as usize]);
                let fields = delimited::fields(record, separator);
                fields.into_iter().any(|f| {
                    let value = delimited::value(&record[f]);
                    value.to_lowercase().contains(&filter)
                })
            });
        }
        if let Some((column, down)) = view.order {
            let mut keyed: Vec<(Key, u32)> = rows
                .into_iter()
                .map(|r| {
                    let record = own(&index.records[r as usize]);
                    let field = delimited::fields(record, separator).into_iter().nth(column);
                    let value = field.map(|f| delimited::value(&record[f]));
                    (value.map_or(Key::Empty, |v| Key::of(&v)), r)
                })
                .collect();
            // Stable: what is equal keeps the order of the file.
            keyed.sort_by(|(a, _), (b, _)| a.compare(b, down));
            rows = keyed.into_iter().map(|(_, r)| r).collect();
        }
        let mut widths = vec![0; columns];
        let first = names.iter().flatten().take(columns).enumerate();
        for (i, name) in first {
            widths[i] = name.chars().count();
        }
        for row in rows.iter().take(200) {
            let record = values(own(&index.records[*row as usize]), separator);
            for (width, value) in widths.iter_mut().zip(record) {
                *width = (*width).max(value.chars().count());
            }
        }
        Ok(Self {
            index,
            columns,
            names,
            rows,
            widths,
        })
    }

    /// The record of a row, its text and where the text begins.
    pub fn row<'a>(&self, text: &'a str, row: usize) -> Option<(usize, usize, &'a str)> {
        let record = *self.rows.get(row)? as usize;
        let r = self.index.records.get(record)?;
        let (start, end) = (r.start as usize, r.end as usize);
        Some((record, start, text.get(start..end)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str =
        "city,guests\nPorto,14\n\"Brno, old\",9\nLyon,\nturku,n/a\n\"Mal\"\"mö\",-2.5,more\n";

    fn first(view: &View) -> Vec<String> {
        let table = Table::read(TEXT, view).unwrap();
        (0..table.rows.len())
            .map(|r| values(table.row(TEXT, r).unwrap().2, ',').remove(0))
            .collect()
    }

    #[test]
    fn records_are_shown_in_the_chosen_order() {
        let all = Table::read(TEXT, &View::default()).unwrap();
        assert_eq!(all.names.as_deref().unwrap(), ["city", "guests"]);
        assert_eq!((all.columns, all.index.mistake_count), (3, 1));
        assert_eq!(all.widths, [9, 6, 4]);
        let order = |column, down| {
            first(&View {
                order: Some((column, down)),
                ..View::default()
            })
        };
        assert_eq!(
            order(0, false),
            ["Brno, old", "Lyon", "Mal\"mö", "Porto", "turku"]
        );
        assert_eq!(
            order(1, false),
            ["Mal\"mö", "Brno, old", "Porto", "turku", "Lyon"]
        );
        assert_eq!(
            order(1, true),
            ["turku", "Porto", "Brno, old", "Mal\"mö", "Lyon"]
        );
        // A column that few records have.
        assert_eq!(order(2, false)[0], "Mal\"mö");
        assert_eq!(order(99, false)[0], "Porto");
    }

    #[test]
    fn a_filter_looks_at_what_fields_say() {
        let found = |filter: &str| {
            first(&View {
                filter: filter.into(),
                ..View::default()
            })
        };
        assert_eq!(found("L\"MÖ"), ["Mal\"mö"]);
        assert_eq!(found("o"), ["Porto", "Brno, old", "Lyon", "Mal\"mö"]);
        // The header is no record.
        assert!(found("guests").is_empty());
    }

    #[test]
    fn a_first_record_with_a_number_is_a_record() {
        let table = Table::read("1,a\n2,b", &View::default()).unwrap();
        assert_eq!((table.names, table.rows.len()), (None, 2));
        assert!(Table::read("\n\n", &View::default()).is_err());
        assert!(number("inf").is_none() && number("-.5").is_some());
    }
}
