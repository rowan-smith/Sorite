//! PostgreSQL plans saved as `EXPLAIN (FORMAT JSON)` output.
//!
//! The document is an array with one object per statement, each holding a
//! `Plan` tree. Exports from some tools wrap that array in a
//! `[{"QUERY PLAN": [...]}]` row; both are read. Text, XML and YAML formats
//! are not read (yet): the error says which format to save.

use serde_json::{Map, Value};

use super::Budgeted;
use super::model::{Engine, Plan, PlanNode, ReadLimits, Statement, TimeScope, Timing};

/// Properties shown as details when present, in this order.
const DETAIL_KEYS: &[&str] = &[
    "Parent Relationship",
    "Subplan Name",
    "Join Type",
    "Strategy",
    "Partial Mode",
    "Scan Direction",
    "Hash Cond",
    "Merge Cond",
    "Join Filter",
    "Index Cond",
    "Recheck Cond",
    "Filter",
    "Rows Removed by Filter",
    "Rows Removed by Join Filter",
    "Rows Removed by Index Recheck",
    "Sort Key",
    "Sort Method",
    "Sort Space Used",
    "Sort Space Type",
    "Group Key",
    "Presorted Key",
    "Workers Planned",
    "Workers Launched",
    "Heap Fetches",
    "Shared Hit Blocks",
    "Shared Read Blocks",
    "Temp Read Blocks",
    "Temp Written Blocks",
    "Peak Memory Usage",
    "Hash Batches",
    "Original Hash Batches",
];

/// Whether `head` looks like a PostgreSQL JSON plan.
pub fn sniff(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    (trimmed.starts_with('[') || trimmed.starts_with('{'))
        && (text.contains("\"Plan\"") || text.contains("\"QUERY PLAN\""))
}

pub fn read(bytes: &[u8], limits: ReadLimits, budget: &Budgeted<'_>) -> Result<Plan, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the plan is not UTF-8 text".to_string())?;
    let text = text.trim_start_matches('\u{feff}');
    // serde_json refuses nesting deeper than 128, so a hostile document
    // cannot exhaust the stack here.
    let value: Value = serde_json::from_str(text).map_err(|e| {
        format!("not a JSON plan ({e}); save the output of EXPLAIN (FORMAT JSON) as it is")
    })?;
    let entries = statements_of(&value)?;
    let mut reader = Reader {
        limits,
        budget,
        nodes: 0,
        actual: false,
    };
    let mut statements = Vec::new();
    for entry in entries {
        statements.push(reader.statement(entry)?);
    }
    Ok(Plan {
        engine: Engine::PostgreSql,
        statements,
        actual: reader.actual,
        nodes: reader.nodes,
    })
}

/// The statement objects: `[{Plan}, …]`, `{Plan}` or `[{"QUERY PLAN": [{Plan}]}]`.
fn statements_of(value: &Value) -> Result<Vec<&Map<String, Value>>, String> {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![value],
        _ => return Err("a JSON plan is an array of statements".into()),
    };
    let mut out = Vec::new();
    for item in items {
        let Value::Object(map) = item else {
            return Err("a statement of a JSON plan is an object".into());
        };
        if let Some(inner) = map.get("QUERY PLAN") {
            match inner {
                Value::Array(inner) => {
                    for item in inner {
                        match item {
                            Value::Object(m) => out.push(m),
                            _ => return Err("a statement of a JSON plan is an object".into()),
                        }
                    }
                }
                Value::Object(m) => out.push(m),
                _ => return Err("`QUERY PLAN` holds no plan".into()),
            }
        } else {
            out.push(map);
        }
    }
    if out.is_empty() {
        return Err("the document holds no statement".into());
    }
    if out.iter().all(|m| !m.contains_key("Plan")) {
        return Err("no statement has a `Plan`; is this EXPLAIN (FORMAT JSON) output?".into());
    }
    Ok(out)
}

struct Reader<'a, 'b> {
    limits: ReadLimits,
    budget: &'a Budgeted<'b>,
    nodes: usize,
    actual: bool,
}

impl Reader<'_, '_> {
    fn statement(&mut self, map: &Map<String, Value>) -> Result<Statement, String> {
        let mut statement = Statement {
            text: map
                .get("Query Text")
                .and_then(Value::as_str)
                .map(str::to_owned),
            ..Statement::default()
        };
        for (key, label) in [
            ("Planning Time", "planning time (ms)"),
            ("Execution Time", "wall-clock execution time (ms)"),
            ("Total Runtime", "total runtime (ms)"),
        ] {
            if let Some(v) = map.get(key).and_then(Value::as_f64) {
                statement
                    .facts
                    .push((label.into(), super::render::number(v)));
            }
        }
        if let Some(Value::Array(triggers)) = map.get("Triggers") {
            for trigger in triggers.iter().take(32) {
                if let (Some(name), Some(time)) = (
                    trigger.get("Trigger Name").and_then(Value::as_str),
                    trigger.get("Time").and_then(Value::as_f64),
                ) {
                    statement.notes.push(format!(
                        "trigger {name}: {} ms",
                        super::render::number(time)
                    ));
                }
            }
        }
        statement.root = match map.get("Plan") {
            Some(Value::Object(plan)) => Some(self.node(plan, 0, 1.0)?),
            Some(_) => return Err("`Plan` is not an object".into()),
            None => None,
        };
        Ok(statement)
    }

    /// `processes` is how many processes run this operator at once: 1, or
    /// the workers plus the leader below a Gather. Their loops run in
    /// parallel, so the operator's elapsed time is its per-loop time ×
    /// loops ÷ processes (an approximation, labelled in the summary).
    fn node(
        &mut self,
        map: &Map<String, Value>,
        depth: usize,
        processes: f64,
    ) -> Result<PlanNode, String> {
        self.budget.check()?;
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return Err(format!(
                "the plan has more than {} operators",
                self.limits.max_nodes
            ));
        }
        if depth >= self.limits.max_depth {
            return Err(format!(
                "the plan nests deeper than {} operators",
                self.limits.max_depth
            ));
        }
        let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_owned);
        let num = |key: &str| {
            map.get(key)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        };
        let operation = text("Node Type").ok_or("an operator has no `Node Type`")?;
        let target = text("Relation Name").map(|relation| {
            let qualified = match text("Schema") {
                Some(schema) => format!("{schema}.{relation}"),
                None => relation,
            };
            match text("Alias") {
                Some(alias) if alias != qualified && !qualified.ends_with(&format!(".{alias}")) => {
                    format!("{qualified} {alias}")
                }
                _ => qualified,
            }
        });
        let target = target.or_else(|| text("CTE Name").map(|c| format!("CTE {c}")));
        let target = target.or_else(|| text("Function Name"));
        let loops = num("Actual Loops");
        let actual_rows = num("Actual Rows");
        let per_loop_time = num("Actual Total Time");
        if actual_rows.is_some() || per_loop_time.is_some() {
            self.actual = true;
        }
        let mut node = PlanNode {
            operation,
            target,
            index: text("Index Name"),
            estimated_rows: num("Plan Rows"),
            actual_rows,
            executions: loops,
            cost: num("Total Cost"),
            timing: per_loop_time.map(|t| {
                // Loops include every worker's, so per-loop time × loops is
                // the time accumulated over all processes.
                let accumulated = t * loops.unwrap_or(1.0);
                let parallel = processes > 1.0;
                Timing {
                    elapsed_ms: accumulated / processes,
                    scope: TimeScope::Inclusive,
                    worker_ms: parallel.then_some(accumulated),
                    workers: parallel.then_some(processes as u32),
                    cpu_ms: None,
                }
            }),
            ..PlanNode::default()
        };
        if text("Parent Relationship").as_deref() == Some("InitPlan") {
            node.defines_cte =
                text("Subplan Name").and_then(|n| n.strip_prefix("CTE ").map(str::to_owned));
        }
        if node.operation == "CTE Scan" {
            node.scans_cte = text("CTE Name");
        }
        if loops == Some(0.0) {
            node.warnings.push("never executed".into());
        }
        for key in DETAIL_KEYS {
            let value = map.get(*key);
            // Zero block and temporary-file counters say nothing.
            if key.ends_with("Blocks") && value.and_then(Value::as_f64) == Some(0.0) {
                continue;
            }
            if let Some(shown) = value.and_then(scalar_or_list) {
                node.details.push(((*key).to_owned(), shown));
            }
        }
        let gather = matches!(node.operation.as_str(), "Gather" | "Gather Merge");
        let below = if gather {
            // The leader takes part unless the plan says otherwise.
            let workers = num("Workers Launched")
                .or(num("Workers Planned"))
                .unwrap_or(0.0);
            (workers + 1.0).max(1.0)
        } else {
            processes
        };
        if let Some(Value::Array(children)) = map.get("Plans") {
            for child in children {
                let Value::Object(child) = child else {
                    return Err("an entry of `Plans` is not an object".into());
                };
                node.children.push(self.node(child, depth + 1, below)?);
            }
        }
        Ok(node)
    }
}

/// A scalar, or a list of scalars joined with commas; nothing nested.
fn scalar_or_list(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_f64().map(super::render::number),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .take(32)
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => n.as_f64().map(super::render::number),
                    _ => None,
                })
                .collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        _ => None,
    }
}
