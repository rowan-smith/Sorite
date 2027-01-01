//! A plan as an inspection: the operator tree, a text rendering with one
//! line per operator, the statements, and findings taken from the plan's
//! own figures.
//!
//! Findings are not advice. They point at the operators the plan itself
//! says are expensive (largest self time, or self cost when the plan has
//! no timings) and at row estimates that differ from the actual rows by
//! [`MISESTIMATE_RATIO`] or more. Self values are derived (an operator's
//! figure minus its children's) and labelled so.

use ide_artifacts::{
    ArtifactSymbol, DocumentEntry, Inspection, Limits, Mapping, MappingTarget, MetaNode,
    Provenance, VirtualDocument,
};

use super::model::{Engine, Plan, PlanNode, TimeScope};

pub const PLAN_KEY: &str = "plan";
pub const FINDINGS_KEY: &str = "findings";
const STATEMENT_PREFIX: &str = "statement-";

/// Estimated and actual rows differing by this factor are reported.
pub const MISESTIMATE_RATIO: f64 = 10.0;
/// Most operators named as the most expensive.
const HOTSPOTS: usize = 3;
/// Most misestimates listed.
const MISESTIMATES: usize = 20;

/// `12`, `0.5`, `1234.57`: at most two decimals, no trailing zeros.
pub fn number(value: f64) -> String {
    if !value.is_finite() {
        return "?".into();
    }
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// What the expensive-operator findings are measured in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Metric {
    /// Actual milliseconds (PostgreSQL EXPLAIN ANALYZE).
    Time,
    /// The engine's estimated cost.
    Cost,
}

impl Metric {
    fn of(plan: &Plan) -> Self {
        // SQL Server records elapsed time per thread, cumulative in row
        // mode and not in batch mode, so self time cannot be derived
        // reliably; its own tools rank operators by estimated cost too.
        if plan.actual && plan.engine == Engine::PostgreSql {
            Metric::Time
        } else {
            Metric::Cost
        }
    }

    fn value(self, node: &PlanNode) -> Option<f64> {
        match self {
            Metric::Time => node.timing.map(|t| t.elapsed_ms),
            Metric::Cost => node.cost,
        }
    }

    /// The node's figure for everything at and below it. Exclusive
    /// (batch mode) times are added up over the subtree; inclusive ones
    /// already cover it.
    fn inclusive(self, node: &PlanNode) -> Option<f64> {
        match (self, node.timing) {
            (Metric::Time, Some(t)) if t.scope == TimeScope::Exclusive => Some(
                t.elapsed_ms
                    + node
                        .children
                        .iter()
                        .filter_map(|c| self.inclusive(c))
                        .sum::<f64>(),
            ),
            _ => self.value(node),
        }
    }

    /// The node's own share: its value minus its children's, never below 0.
    ///
    /// Timed plans: a CTE's plan hangs under some operator but runs inside the scans
    /// that read it, so it is not subtracted from the operator it hangs
    /// under; each scan of the CTE gives up an equal share of the CTE's
    /// figure instead (exact for one scan, approximate for several).
    fn own(self, node: &PlanNode, ctes: &Ctes) -> Option<f64> {
        if let (Metric::Time, Some(t)) = (self, node.timing)
            && t.scope == TimeScope::Exclusive
        {
            return Some(t.elapsed_ms);
        }
        let total = self.value(node)?;
        // Estimated cost works the other way: the operator a CTE hangs
        // under includes the CTE's cost, and a CTE scan does not.
        let timed = self == Metric::Time;
        let children: f64 = node
            .children
            .iter()
            .filter(|c| !timed || c.defines_cte.is_none())
            .filter_map(|c| self.inclusive(c))
            .sum();
        let cte = node
            .scans_cte
            .as_ref()
            .filter(|_| timed)
            .and_then(|name| ctes.get(name))
            .and_then(|(definition, scans)| {
                let value = self.value(definition)?;
                Some(value / (*scans).max(1) as f64)
            })
            .unwrap_or(0.0);
        Some((total - children - cte).max(0.0))
    }

    fn describe(self, value: f64) -> String {
        match self {
            Metric::Time => format!("{} ms", number(value)),
            Metric::Cost => format!("cost {}", number(value)),
        }
    }
}

/// Per statement: each CTE's plan and how many scans read it.
type Ctes<'p> = std::collections::HashMap<String, (&'p PlanNode, usize)>;

fn ctes_of(root: &PlanNode) -> Ctes<'_> {
    let mut found: Ctes<'_> = std::collections::HashMap::new();
    let mut scans: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(name) = &node.defines_cte {
            found.insert(name.clone(), (node, 0));
        }
        if let Some(name) = &node.scans_cte {
            *scans.entry(name.as_str()).or_default() += 1;
        }
        stack.extend(node.children.iter());
    }
    for (name, entry) in found.iter_mut() {
        entry.1 = scans.get(name.as_str()).copied().unwrap_or(0);
    }
    found
}

/// One operator as rendered, for symbols and findings.
struct Placed<'p> {
    node: &'p PlanNode,
    title: String,
    /// Line in the plan document (1-based).
    line: u32,
    statement: usize,
}

/// The inspection and every document, built in one pass.
#[derive(Debug)]
pub struct Built {
    pub inspection: Inspection,
    pub documents: Vec<VirtualDocument>,
}

pub fn build(plan: &Plan, name: &str, limits: &Limits) -> Built {
    let metric = Metric::of(plan);
    let ctes: Vec<Ctes<'_>> = plan
        .statements
        .iter()
        .map(|s| s.root.as_ref().map(ctes_of).unwrap_or_default())
        .collect();
    let mut text = String::new();
    let mut line: u32 = 0;
    let mut push = |text: &mut String, s: &str| {
        text.push_str(s);
        text.push('\n');
        line += 1;
        line
    };
    let mut placed: Vec<Placed<'_>> = Vec::new();
    let mut nodes: Vec<MetaNode> = Vec::new();
    let mut symbols: Vec<ArtifactSymbol> = Vec::new();
    let mut documents = Vec::new();
    let mut entries = Vec::new();
    let mut truncated = false;
    let max_items = limits.max_items;

    for (index, statement) in plan.statements.iter().enumerate() {
        let number_label = index + 1;
        let first_line = statement
            .text
            .as_deref()
            .and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(|l| short(l, 100));
        let heading = match &first_line {
            Some(l) => format!("Statement {number_label}: {l}"),
            None => format!("Statement {number_label}"),
        };
        let statement_line = push(&mut text, &heading);
        let facts = statement
            .facts
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join(" · ");
        if !facts.is_empty() {
            push(&mut text, &format!("  {facts}"));
        }
        let statement_key = statement
            .text
            .as_ref()
            .map(|_| format!("{STATEMENT_PREFIX}{number_label}"));
        if nodes.len() + 1 < max_items {
            nodes.push(MetaNode {
                depth: 0,
                label: heading.clone(),
                detail: (!facts.is_empty()).then(|| facts.clone()),
                document: Some(PLAN_KEY.into()),
                warning: None,
            });
        } else {
            truncated = true;
        }
        if symbols.len() < max_items {
            symbols.push(ArtifactSymbol {
                name: heading.clone(),
                kind: "statement".into(),
                document: Some(PLAN_KEY.into()),
                line: Some(statement_line),
                unmapped: None,
            });
        }
        if let (Some(key), Some(statement_text)) = (&statement_key, &statement.text)
            && entries.len() + 2 < max_items
        {
            entries.push(DocumentEntry {
                key: key.clone(),
                title: format!("Statement {number_label} (SQL)"),
                provenance: Provenance::Original,
                tool: None,
            });
            documents.push(document(
                key,
                &format!("Statement {number_label}"),
                Some("sql"),
                statement_text.clone(),
                Vec::new(),
                limits,
            ));
        }
        if let Some(root) = &statement.root {
            let mut stack: Vec<(&PlanNode, usize)> = vec![(root, 0)];
            while let Some((node, depth)) = stack.pop() {
                let title = node.title();
                let metrics = metrics(node, metric, &ctes[index], plan.engine);
                let indent = "  ".repeat(depth + 1);
                let node_line = push(&mut text, &format!("{indent}-> {title}   {metrics}"));
                for (key, value) in &node.details {
                    push(
                        &mut text,
                        &format!("{indent}     {key}: {}", short(value, 400)),
                    );
                }
                for warning in &node.warnings {
                    push(&mut text, &format!("{indent}     ! {warning}"));
                }
                if nodes.len() < max_items {
                    nodes.push(MetaNode {
                        depth: u16::try_from(depth + 1).unwrap_or(u16::MAX),
                        label: title.clone(),
                        detail: Some(metrics),
                        document: Some(PLAN_KEY.into()),
                        warning: None,
                    });
                } else {
                    truncated = true;
                }
                if symbols.len() < max_items {
                    symbols.push(ArtifactSymbol {
                        name: title.clone(),
                        kind: "operator".into(),
                        document: Some(PLAN_KEY.into()),
                        line: Some(node_line),
                        unmapped: None,
                    });
                } else {
                    truncated = true;
                }
                placed.push(Placed {
                    node,
                    title,
                    line: node_line,
                    statement: number_label,
                });
                for child in node.children.iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        for note in &statement.notes {
            push(&mut text, &format!("  ! {note}"));
        }
        push(&mut text, "");
    }

    let (findings_text, findings_mappings, finding_count) = findings(plan, metric, &placed, &ctes);
    entries.insert(
        0,
        DocumentEntry {
            key: FINDINGS_KEY.into(),
            title: "Findings".into(),
            provenance: Provenance::Metadata,
            tool: None,
        },
    );
    entries.insert(
        0,
        DocumentEntry {
            key: PLAN_KEY.into(),
            title: "Plan".into(),
            provenance: Provenance::Metadata,
            tool: None,
        },
    );
    documents.insert(
        0,
        document(
            FINDINGS_KEY,
            "Findings",
            None,
            findings_text,
            findings_mappings,
            limits,
        ),
    );
    documents.insert(0, document(PLAN_KEY, name, None, text, Vec::new(), limits));

    let mut summary = vec![
        ("engine".into(), plan.engine.label().into()),
        (
            "figures".into(),
            if plan.actual {
                "actual (measured when the plan was captured) and estimated".into()
            } else {
                "estimated only".into()
            },
        ),
        ("statements".into(), plan.statements.len().to_string()),
        ("operators".into(), plan.nodes.to_string()),
        ("findings".into(), finding_count.to_string()),
        (
            "times".into(),
            match (plan.actual, plan.engine) {
                (false, _) => "none: the plan was not executed, so its costs are estimates in the engine's own unit, not milliseconds".into(),
                (true, Engine::PostgreSql) => "operator times include everything below the operator; below a Gather they are averaged over the processes, and worker time is the sum over all of them; wall-clock time is the statement's execution time".into(),
                (true, Engine::SqlServer) => "row mode times include everything below the operator and batch mode times are the operator's own; the slowest thread is shown, worker time is the sum over threads; wall-clock time is the statement's elapsed time".into(),
            },
        ),
        (
            "ranked by".into(),
            match metric {
                Metric::Time => "self time: an operator's time minus its children's (derived; approximate for parallel workers and repeated subplans)".into(),
                Metric::Cost => "self cost: an operator's estimated cost minus its children's (derived from the engine's estimate)".into(),
            },
        ),
    ];
    if let Some(first) = plan.statements.first() {
        summary.extend(first.facts.iter().cloned());
    }
    if summary.len() > max_items {
        summary.truncate(max_items);
        truncated = true;
    }
    Built {
        inspection: Inspection {
            kind: format!("{} execution plan", plan.engine.label()),
            summary,
            nodes,
            symbols,
            documents: entries,
            warnings: Vec::new(),
            anchors: Vec::new(),
            ranges: Vec::new(),
            truncated,
            pictures: Vec::new(),
            fonts: Vec::new(),
        },
        documents,
    }
}

/// An operator's measured time in words that say what it covers.
fn timing_text(timing: &super::model::Timing, engine: Engine) -> String {
    let elapsed = number(timing.elapsed_ms);
    let mut text = match (timing.scope, timing.workers, engine) {
        (TimeScope::Exclusive, _, _) => format!("{elapsed} ms own (batch mode)"),
        (TimeScope::Inclusive, Some(_), Engine::PostgreSql) => {
            format!("{elapsed} ms incl. (average per process)")
        }
        (TimeScope::Inclusive, Some(_), Engine::SqlServer) => {
            format!("{elapsed} ms incl. (slowest thread)")
        }
        (TimeScope::Inclusive, None, _) => format!("{elapsed} ms incl."),
    };
    if let (Some(worker), Some(workers)) = (timing.worker_ms, timing.workers) {
        text.push_str(&format!(
            " · {} ms worker time over {workers} {}",
            number(worker),
            match engine {
                Engine::PostgreSql => "processes",
                Engine::SqlServer => "threads",
            }
        ));
    }
    if let Some(cpu) = timing.cpu_ms {
        text.push_str(&format!(" · CPU {} ms", number(cpu)));
    }
    text
}

fn metrics(node: &PlanNode, metric: Metric, ctes: &Ctes<'_>, engine: Engine) -> String {
    let mut parts = Vec::new();
    if let Some(cost) = node.cost {
        parts.push(format!("cost {}", number(cost)));
    }
    if let Some(rows) = node.estimated_rows {
        parts.push(format!("est {} rows", number(rows)));
    }
    if let Some(rows) = node.actual_rows {
        let mut actual = format!("actual {} rows", number(rows));
        if let Some(n) = node.executions
            && n != 1.0
        {
            actual.push_str(&format!(" × {}", number(n)));
        }
        parts.push(actual);
    }
    if let Some(timing) = node.timing {
        parts.push(timing_text(&timing, engine));
        if metric == Metric::Time
            && let Some(own) = metric.own(node, ctes)
            && timing.scope == TimeScope::Inclusive
        {
            parts.push(format!("self {} ms", number(own)));
        }
    }
    if metric == Metric::Cost
        && let Some(own) = metric.own(node, ctes)
    {
        parts.push(format!("self cost {}", number(own)));
    }
    parts.join(" · ")
}

/// The findings document, its mappings to plan lines, and how many
/// findings there are.
fn findings(
    plan: &Plan,
    metric: Metric,
    placed: &[Placed<'_>],
    ctes: &[Ctes<'_>],
) -> (String, Vec<Mapping>, usize) {
    let mut text = String::new();
    let mut mappings = Vec::new();
    let mut line: u32 = 0;
    let mut count = 0;
    let mut push = |text: &mut String, s: &str, target: Option<u32>| {
        text.push_str(s);
        text.push('\n');
        line += 1;
        if let Some(target) = target {
            mappings.push(Mapping {
                line,
                target: MappingTarget::Document {
                    key: PLAN_KEY.into(),
                    line: target,
                },
            });
        }
    };
    push(
        &mut text,
        &format!(
            "Findings from the plan's own figures ({}). They point at what the plan records; they are not tuning advice.",
            plan.engine.label()
        ),
        None,
    );
    push(&mut text, "", None);

    let total: f64 = plan
        .statements
        .iter()
        .filter_map(|s| s.root.as_ref())
        .filter_map(|r| metric.value(r))
        .sum();
    let mut ranked: Vec<(f64, &Placed<'_>)> = placed
        .iter()
        .filter_map(|p| metric.own(p.node, &ctes[p.statement - 1]).map(|v| (v, p)))
        .filter(|(v, _)| *v > 0.0)
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let parallel = placed
        .iter()
        .any(|p| p.node.timing.is_some_and(|t| t.workers.is_some()));
    if !ranked.is_empty() {
        push(
            &mut text,
            match metric {
                Metric::Time if parallel => {
                    "Most self time (approximate: parallel workers overlap, so these are not shares of the statement):"
                }
                Metric::Time => "Most self time:",
                Metric::Cost => "Most self cost (estimated):",
            },
            None,
        );
        for (value, p) in ranked.iter().take(HOTSPOTS) {
            // Parallel operators overlap in time, so a share of the
            // statement would not mean anything there.
            let share = if total > 0.0 && (metric == Metric::Cost || !parallel) {
                format!(", {}% of the total", number(value / total * 100.0))
            } else {
                String::new()
            };
            push(
                &mut text,
                &format!(
                    "  - {} (statement {}): {}{share}",
                    p.title,
                    p.statement,
                    metric.describe(*value)
                ),
                Some(p.line),
            );
            count += 1;
        }
        push(&mut text, "", None);
    }

    let mut misestimates: Vec<(f64, &Placed<'_>, f64, f64)> = placed
        .iter()
        .filter(|p| p.node.executions.is_none_or(|n| n > 0.0))
        .filter_map(|p| {
            let (estimated, actual) = (p.node.estimated_rows?, p.node.actual_rows?);
            let ratio = estimated.max(1.0) / actual.max(1.0);
            let ratio = ratio.max(1.0 / ratio);
            (ratio >= MISESTIMATE_RATIO).then_some((ratio, p, estimated, actual))
        })
        .collect();
    misestimates.sort_by(|a, b| b.0.total_cmp(&a.0));
    if !misestimates.is_empty() {
        push(
            &mut text,
            &format!(
                "Row estimates off by {}× or more (per execution):",
                number(MISESTIMATE_RATIO)
            ),
            None,
        );
        for (ratio, p, estimated, actual) in misestimates.iter().take(MISESTIMATES) {
            push(
                &mut text,
                &format!(
                    "  - {} (statement {}): estimated {}, actual {} ({}×)",
                    p.title,
                    p.statement,
                    number(*estimated),
                    number(*actual),
                    number(*ratio)
                ),
                Some(p.line),
            );
            count += 1;
        }
        if misestimates.len() > MISESTIMATES {
            push(
                &mut text,
                &format!("  … and {} more", misestimates.len() - MISESTIMATES),
                None,
            );
        }
        push(&mut text, "", None);
    }

    let warned: Vec<&Placed<'_>> = placed
        .iter()
        .filter(|p| p.node.warnings.iter().any(|w| w != "never executed"))
        .collect();
    let notes: Vec<(usize, &String)> = plan
        .statements
        .iter()
        .enumerate()
        .flat_map(|(i, s)| s.notes.iter().map(move |n| (i + 1, n)))
        .collect();
    if !warned.is_empty() || !notes.is_empty() {
        push(&mut text, "Recorded by the engine:", None);
        for p in warned.iter().take(64) {
            for warning in p.node.warnings.iter().filter(|w| *w != "never executed") {
                push(
                    &mut text,
                    &format!("  - {}: {warning}", p.title),
                    Some(p.line),
                );
                count += 1;
            }
        }
        for (statement, note) in notes.iter().take(64) {
            push(
                &mut text,
                &format!("  - statement {statement}: {note}"),
                None,
            );
            count += 1;
        }
        push(&mut text, "", None);
    }
    if count == 0 {
        push(&mut text, "Nothing to report.", None);
    }
    if !plan.actual {
        push(
            &mut text,
            "This plan has no actual figures. Actual plans (EXPLAIN ANALYZE, an actual execution plan) run the statement; capture one only where running it is safe.",
            None,
        );
    }
    (text, mappings, count)
}

fn document(
    key: &str,
    title: &str,
    language: Option<&str>,
    mut text: String,
    mut mappings: Vec<Mapping>,
    limits: &Limits,
) -> VirtualDocument {
    let truncated = text.len() > limits.max_document_bytes;
    if truncated {
        let mut end = limits.max_document_bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        let lines = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
        mappings.retain(|m| m.line <= lines);
    }
    mappings.truncate(limits.max_mappings);
    VirtualDocument {
        key: key.into(),
        title: title.into(),
        language: language.map(str::to_owned),
        text,
        provenance: if language.is_some() {
            Provenance::Original
        } else {
            Provenance::Metadata
        },
        unmapped: mappings
            .is_empty()
            .then(|| "plan text has no source lines".to_owned()),
        mappings,
        truncated,
        addresses: Vec::new(),
    }
}

fn short(text: &str, max: usize) -> String {
    let one_line = text.replace(['\n', '\r'], " ");
    if one_line.chars().count() <= max {
        return one_line;
    }
    let mut cut: String = one_line.chars().take(max).collect();
    cut.push('…');
    cut
}
