//! LCOV tracefiles: `SF:` opens a file's record, `end_of_record` closes
//! it; `DA:line,hits`, `BRDA:line,block,branch,taken`,
//! `FN:line[,end],name` and `FNDA:hits,name` carry the data. Summary
//! records (`LF`, `LH`, `BRF`, `FNF`…) are recomputed, not trusted.

use std::collections::BTreeMap;

use crate::{Builder, CoverageError, Format, Report};

pub(crate) fn parse(text: &str) -> Result<Report, CoverageError> {
    let mut b = Builder::new(Format::Lcov);
    let mut file: Option<usize> = None;
    // Function start lines by name, until FNDA gives the hits.
    let mut starts: BTreeMap<String, u32> = BTreeMap::new();
    // (line, block, branch) -> taken, so repeated BRDA records merge.
    let mut branches: BTreeMap<(u32, String), (u32, u32)> = BTreeMap::new();
    let mut saw_file = false;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        match key {
            "SF" => {
                if file.is_some() {
                    return Err(b.malformed(format!(
                        "line {}: `SF` before the previous `end_of_record`",
                        number + 1
                    )));
                }
                if value.is_empty() {
                    return Err(b.malformed(format!("line {}: empty `SF`", number + 1)));
                }
                saw_file = true;
                file = Some(b.file(value).unwrap_or(usize::MAX));
            }
            "end_of_record" => {
                if let Some(f) = file.take() {
                    flush(&mut b, f, &mut starts, &mut branches);
                }
            }
            "DA" => {
                let f = file.ok_or_else(|| outside(&b, number))?;
                let mut parts = value.split(',');
                match (
                    parts.next().and_then(|v| v.trim().parse::<u32>().ok()),
                    parts.next().and_then(count),
                ) {
                    (Some(l), Some(hits)) => b.line(f, l, hits, None),
                    _ => b.report.dropped_records += 1,
                }
            }
            "BRDA" => {
                let f = file.ok_or_else(|| outside(&b, number))?;
                let parts: Vec<&str> = value.split(',').collect();
                let parsed = (parts.len() >= 4)
                    .then(|| parts[0].trim().parse::<u32>().ok())
                    .flatten();
                match parsed {
                    Some(l) if f != usize::MAX => {
                        // `-` means the block never ran.
                        let taken = count(parts[3]).unwrap_or(0);
                        let key = (l, format!("{},{}", parts[1], parts[2]));
                        let entry = branches.entry(key).or_insert((0, 0));
                        entry.0 = entry
                            .0
                            .saturating_add(taken.min(u64::from(u32::MAX)) as u32);
                        entry.1 = 1;
                    }
                    Some(_) => {}
                    None => b.report.dropped_records += 1,
                }
            }
            "FN" => {
                let f = file.ok_or_else(|| outside(&b, number))?;
                // `FN:line,name` or (LCOV 2) `FN:line,end,name`; a name
                // may itself hold commas.
                let (start, after) = value.split_once(',').unwrap_or((value, ""));
                let start = start.trim().parse::<u32>().ok();
                let name = match after.split_once(',') {
                    Some((end, name)) if end.trim().parse::<u32>().is_ok() => name,
                    _ => after,
                };
                match start {
                    Some(start) if !name.is_empty() && f != usize::MAX => {
                        if starts.len() < crate::MAX_FUNCTIONS {
                            starts.insert(name.to_owned(), start);
                        }
                    }
                    Some(_) if f == usize::MAX => {}
                    _ => b.report.dropped_records += 1,
                }
            }
            "FNDA" => {
                let f = file.ok_or_else(|| outside(&b, number))?;
                match value.split_once(',') {
                    Some((hits, name)) if count(hits).is_some() && !name.is_empty() => {
                        let line = starts.get(name).copied();
                        b.function(f, name, line, count(hits).unwrap_or(0));
                    }
                    _ => b.report.dropped_records += 1,
                }
            }
            // Test names, summaries and other records carry nothing the
            // model keeps.
            "TN" | "LF" | "LH" | "BRF" | "BRH" | "FNF" | "FNH" | "VER" | "FNL" | "FNA" => {}
            _ => {
                if !saw_file && number < 8 {
                    return Err(CoverageError::Unrecognised);
                }
                b.report.dropped_records += 1;
            }
        }
    }
    if let Some(f) = file.take() {
        // A last record without `end_of_record`: keep what it said.
        flush(&mut b, f, &mut starts, &mut branches);
    }
    if !saw_file {
        return Err(b.malformed("no `SF` record"));
    }
    Ok(b.finish())
}

fn outside(b: &Builder, number: usize) -> CoverageError {
    b.malformed(format!("line {}: a record outside `SF`", number + 1))
}

fn count(text: &str) -> Option<u64> {
    let text = text.trim();
    if text == "-" {
        return Some(0);
    }
    // Some tools write counts as floats (`1.0e+3`).
    text.parse::<u64>().ok().or_else(|| {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.min(u64::MAX as f64) as u64)
    })
}

fn flush(
    b: &mut Builder,
    file: usize,
    starts: &mut BTreeMap<String, u32>,
    branches: &mut BTreeMap<(u32, String), (u32, u32)>,
) {
    // Functions declared without hits never ran.
    for (name, line) in std::mem::take(starts) {
        // `function` adds zero hits and fills in a missing start line.
        b.function(file, &name, Some(line), 0);
    }
    let mut per_line: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    for ((line, _), (taken, one)) in std::mem::take(branches) {
        let e = per_line.entry(line).or_insert((0, 0));
        e.0 += u32::from(taken > 0);
        e.1 += one;
    }
    for (line, (covered, total)) in per_line {
        b.branches(file, line, covered, total);
    }
}
