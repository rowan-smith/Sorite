//! Tables with their columns under each other. Nothing else is changed: how
//! far a line stands in is a matter of taste.

use std::ops::Range;

use ide_language_api::analysis::TextEdit;

use crate::read::{Feature, Row};

/// The edits for the tables in `range`.
pub fn tables(text: &str, feature: &Feature, range: &Range<usize>) -> Vec<TextEdit> {
    let blocks = feature.blocks.iter();
    let all = blocks.flat_map(|b| {
        let steps = b.steps.iter().filter_map(|s| s.table.as_deref());
        steps.chain([b.rows.as_slice()])
    });
    let mut out = Vec::new();
    for rows in all {
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            continue;
        };
        if first.at.start < range.end && range.start < last.at.end {
            table(text, rows, &mut out);
        }
    }
    out
}

fn table(text: &str, rows: &[Row], out: &mut Vec<TextEdit>) {
    // A row that is not closed is being written.
    if rows.iter().any(|r| !text[r.at.clone()].ends_with('|')) {
        return;
    }
    let wide = |row: &Row, n: usize| {
        let cell = row.cells.get(n);
        cell.map_or(0, |c| text[c.at.clone()].chars().count())
    };
    let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|n| rows.iter().map(|r| wide(r, n)).max().unwrap_or(0))
        .collect();
    let indent = |row: &Row| {
        let line = text[..row.at.start].rfind('\n').map_or(0, |n| n + 1);
        line..row.at.start
    };
    let first = &text[indent(&rows[0])];
    for row in rows {
        let mut line = String::from("|");
        for (n, cell) in row.cells.iter().enumerate() {
            let said = &text[cell.at.clone()];
            let space = " ".repeat(widths[n] - said.chars().count());
            // Numbers stand at the right.
            let number = said.parse::<f64>().is_ok();
            line += &match number {
                true => format!(" {space}{said} |"),
                false => format!(" {said}{space} |"),
            };
        }
        if text[row.at.clone()] != line {
            out.push(TextEdit {
                range: row.at.clone(),
                text: line,
            });
        }
        let before = indent(row);
        if &text[before.clone()] != first {
            out.push(TextEdit {
                range: before,
                text: first.to_owned(),
            });
        }
    }
    out.sort_by_key(|e| (e.range.start, e.range.end));
}
