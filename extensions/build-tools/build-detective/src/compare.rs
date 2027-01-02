//! Two builds beside each other.

use std::collections::HashMap;

use crate::{Level, Report};

/// What one step took in both builds. `None`: it did not run in that one.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub name: String,
    pub detail: String,
    pub old: Option<f64>,
    pub new: Option<f64>,
}

impl Change {
    pub fn by(&self) -> f64 {
        self.new.unwrap_or(0.0) - self.old.unwrap_or(0.0)
    }
}

/// How two builds differ.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// What makes them builds of another kind, in sentences. Empty when
    /// nothing in the reports does.
    pub unlike: Vec<String>,
    /// The largest difference first.
    pub rows: Vec<Change>,
}

/// Compare `new` with `old`, by steps of `level`.
///
/// # Errors
///
/// When they are not reports of one tool.
pub fn compare(old: &Report, new: &Report, level: Level) -> Result<Comparison, String> {
    if old.tool != new.tool {
        return Err(format!(
            "One report is from {} and the other from {}. They cannot be compared.",
            old.tool.label(),
            new.tool.label()
        ));
    }
    let mut unlike = Vec::new();
    for (name, now) in &new.kind {
        match old.kind.iter().find(|(n, _)| n == name) {
            Some((_, was)) if was == now => {}
            Some((_, was)) => unlike.push(format!("{name}: {was} before, {now} now.")),
            None => unlike.push(format!("{name}: {now} now, not recorded before.")),
        }
    }
    if old.title != new.title {
        unlike.push(format!("Built before: {}. Now: {}.", old.title, new.title));
    }
    match (old.fresh, new.fresh) {
        (Some(0), Some(n)) if n > 0 => unlike.push(format!(
            "The build before did everything. This one left out {n} that did not change."
        )),
        (Some(n), Some(0)) if n > 0 => unlike.push(format!(
            "This build did everything. The one before left out {n} that did not change."
        )),
        _ => {}
    }
    if old.ok == Some(false) || new.ok == Some(false) {
        unlike.push("One of them failed, so it may have stopped early.".into());
    }
    // A package with another version is still the same step.
    let key = |name: &str, detail: &str| {
        let detail = match level {
            Level::Unit => detail.split_once(", ").map_or("", |(_, target)| target),
            _ => detail,
        };
        (name.to_owned(), detail.to_owned())
    };
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    let mut rows: Vec<Change> = Vec::new();
    for (report, is_new) in [(old, false), (new, true)] {
        for row in report.rows(level) {
            let key = key(&row.name, &row.detail);
            let i = *at.entry(key.clone()).or_insert_with(|| {
                rows.push(Change {
                    name: key.0,
                    detail: key.1,
                    old: None,
                    new: None,
                });
                rows.len() - 1
            });
            let side = if is_new {
                &mut rows[i].new
            } else {
                &mut rows[i].old
            };
            *side = Some(side.unwrap_or(0.0) + row.own);
        }
    }
    rows.sort_by(|a, b| {
        let size = |c: &Change| c.by().abs();
        size(b)
            .total_cmp(&size(a))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Comparison { unlike, rows })
}
