//! SQL Server showplan XML (`.sqlplan` files, `SET STATISTICS XML`,
//! `SET SHOWPLAN_XML`), estimated or actual.
//!
//! Elements are matched by local name, so every showplan schema version
//! reads alike. A DTD is refused (no entity expansion) and the node count
//! is bounded before parsing finishes.

use roxmltree::{Document, Node, ParsingOptions};

use super::Budgeted;
use super::model::{Engine, Plan, PlanNode, ReadLimits, Statement, TimeScope, Timing};

/// Most XML nodes parsed.
const MAX_XML_NODES: u32 = 2_000_000;
/// Longest attribute text kept in a detail or warning.
const MAX_TEXT: usize = 400;
/// Longest statement text kept.
const MAX_STATEMENT: usize = 64 * 1024;

/// Whether this looks like a showplan document.
pub fn sniff(name_extension: Option<&str>, head: &[u8]) -> bool {
    name_extension == Some("sqlplan") || String::from_utf8_lossy(head).contains("<ShowPlanXML")
}

pub fn read(bytes: &[u8], limits: ReadLimits, budget: &Budgeted<'_>) -> Result<Plan, String> {
    let text = decode(bytes)?;
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = Document::parse_with_options(&text, options)
        .map_err(|e| format!("not a readable showplan document: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "ShowPlanXML" {
        return Err("the document is not a SQL Server showplan (no ShowPlanXML root)".into());
    }
    let mut reader = Reader {
        limits,
        budget,
        nodes: 0,
        actual: false,
    };
    let mut statements = Vec::new();
    for stmt in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "StmtSimple")
    {
        budget.check()?;
        if statements.len() >= 1_000 {
            return Err("the plan has more than 1000 statements".into());
        }
        statements.push(reader.statement(stmt)?);
    }
    if statements.is_empty() {
        return Err("the showplan holds no statement".into());
    }
    Ok(Plan {
        engine: Engine::SqlServer,
        statements,
        actual: reader.actual,
        nodes: reader.nodes,
    })
}

/// SSMS saves plans as UTF-16 with a byte-order mark; other tools as UTF-8.
fn decode(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |le: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16(&units).map_err(|_| "the plan is not valid UTF-16 text".to_string())
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(true),
        [0xFE, 0xFF, ..] => utf16(false),
        _ => {
            let text = std::str::from_utf8(bytes).map_err(|_| "the plan is not UTF-8 text")?;
            Ok(text.trim_start_matches('\u{feff}').to_owned())
        }
    }
}

struct Reader<'a, 'b> {
    limits: ReadLimits,
    budget: &'a Budgeted<'b>,
    nodes: usize,
    actual: bool,
}

/// What belongs to one RelOp, found without crossing into child RelOps.
#[derive(Default)]
struct Parts<'a, 'i> {
    children: Vec<Node<'a, 'i>>,
    object: Option<Node<'a, 'i>>,
    runtime: Vec<Node<'a, 'i>>,
    warnings: Vec<Node<'a, 'i>>,
    predicates: Vec<(String, String)>,
}

impl Reader<'_, '_> {
    fn statement(&mut self, stmt: Node<'_, '_>) -> Result<Statement, String> {
        let mut statement = Statement {
            text: stmt
                .attribute("StatementText")
                .map(|t| clip_to(t, MAX_STATEMENT)),
            ..Statement::default()
        };
        for (attribute, label) in [
            ("StatementType", "statement type"),
            ("StatementSubTreeCost", "estimated cost"),
            ("StatementEstRows", "estimated rows"),
            ("StatementOptmLevel", "optimisation level"),
            ("StatementOptmEarlyAbortReason", "optimisation ended early"),
            ("CardinalityEstimationModelVersion", "cardinality model"),
        ] {
            if let Some(value) = stmt.attribute(attribute) {
                statement.facts.push((label.into(), clip(value)));
            }
        }
        let Some(query_plan) = child(stmt, "QueryPlan") else {
            return Ok(statement);
        };
        if let Some(stats) = child(query_plan, "QueryTimeStats") {
            for (attribute, label) in [
                ("ElapsedTime", "wall-clock elapsed (ms)"),
                ("CpuTime", "CPU across workers (ms)"),
            ] {
                if let Some(value) = stats.attribute(attribute) {
                    statement.facts.push((label.into(), clip(value)));
                }
            }
        }
        if let Some(grant) = child(query_plan, "MemoryGrantInfo")
            && let Some(granted) = grant.attribute("GrantedMemory")
        {
            statement
                .facts
                .push(("memory grant (KB)".into(), clip(granted)));
        }
        if let Some(warnings) = child(query_plan, "Warnings") {
            statement.notes.extend(warning_texts(warnings));
        }
        if let Some(missing) = child(query_plan, "MissingIndexes") {
            statement.notes.extend(missing_indexes(missing));
        }
        statement.root = match child(query_plan, "RelOp") {
            Some(relop) => Some(self.relop(relop, 0)?),
            None => None,
        };
        Ok(statement)
    }

    fn relop(&mut self, relop: Node<'_, '_>, depth: usize) -> Result<PlanNode, String> {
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
        let num = |name: &str| {
            relop
                .attribute(name)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let mut parts = Parts::default();
        collect(relop, &mut parts, 0, self.limits.max_depth * 4)?;
        let operation = relop
            .attribute("PhysicalOp")
            .ok_or("an operator has no PhysicalOp")?
            .to_owned();
        let mut node = PlanNode {
            estimated_rows: num("EstimateRows"),
            cost: num("EstimatedTotalSubtreeCost"),
            ..PlanNode::default()
        };
        if let Some(logical) = relop.attribute("LogicalOp")
            && logical != operation
        {
            node.details
                .push(("logical operator".into(), clip(logical)));
        }
        node.operation = operation;
        if let Some(mode) = relop.attribute("EstimatedExecutionMode") {
            node.details.push(("execution mode".into(), clip(mode)));
        }
        if let Some(object) = parts.object {
            let part = |name: &str| object.attribute(name).map(str::to_owned);
            let table = [part("Database"), part("Schema"), part("Table")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(".");
            if !table.is_empty() {
                node.target = Some(match part("Alias") {
                    Some(alias) => format!("{table} {alias}"),
                    None => table,
                });
            }
            node.index = part("Index");
        }
        node.details.extend(parts.predicates);
        if !parts.runtime.is_empty() {
            // In a parallel branch every thread reports its own
            // executions, while the estimate covers the whole branch: one
            // execution of the branch is one execution on every thread.
            let (mut rows, mut executions, mut threads) = (0.0, 0.0_f64, 0u32);
            let (mut slowest, mut summed, mut timed, mut cpu) =
                (None::<f64>, 0.0, 0u32, None::<f64>);
            let mut batch = false;
            for thread in &parts.runtime {
                let value = |name: &str| {
                    thread
                        .attribute(name)
                        .and_then(|v| v.parse::<f64>().ok())
                        .filter(|v| v.is_finite())
                };
                let ran = value("ActualExecutions").unwrap_or(0.0);
                rows += value("ActualRows").unwrap_or(0.0);
                executions = executions.max(ran);
                if ran == 0.0 {
                    // The coordinator thread of a parallel branch reports
                    // itself without taking part.
                    continue;
                }
                threads += 1;
                if let Some(ms) = value("ActualElapsedms") {
                    slowest = Some(slowest.map_or(ms, |e: f64| e.max(ms)));
                    summed += ms;
                    timed += 1;
                }
                if let Some(ms) = value("ActualCPUms") {
                    cpu = Some(cpu.unwrap_or(0.0) + ms);
                }
                batch |= thread.attribute("ActualExecutionMode") == Some("Batch");
            }
            self.actual = true;
            node.executions = Some(executions);
            node.actual_rows = Some(if executions > 0.0 {
                rows / executions
            } else {
                0.0
            });
            // Row mode times include the operators below; batch mode
            // times are the operator's own.
            node.timing = slowest.map(|elapsed_ms| Timing {
                elapsed_ms,
                scope: if batch {
                    TimeScope::Exclusive
                } else {
                    TimeScope::Inclusive
                },
                worker_ms: (timed > 1).then_some(summed),
                workers: (threads > 1).then_some(threads),
                cpu_ms: cpu,
            });
            if executions == 0.0 {
                node.warnings.push("never executed".into());
            }
        }
        for warnings in parts.warnings {
            node.warnings.extend(warning_texts(warnings));
        }
        for child in parts.children {
            node.children.push(self.relop(child, depth + 1)?);
        }
        Ok(node)
    }
}

/// Walk below `node` without entering child RelOps.
fn collect<'a, 'i>(
    node: Node<'a, 'i>,
    parts: &mut Parts<'a, 'i>,
    depth: usize,
    max_depth: usize,
) -> Result<(), String> {
    if depth > max_depth {
        return Err("the plan's XML nests too deeply".into());
    }
    for element in node.children().filter(Node::is_element) {
        match element.tag_name().name() {
            "RelOp" => parts.children.push(element),
            "RunTimeInformation" => {
                parts.runtime.extend(element.children().filter(|n| {
                    n.is_element() && n.tag_name().name() == "RunTimeCountersPerThread"
                }))
            }
            "Warnings" => parts.warnings.push(element),
            "Object" => {
                if parts.object.is_none() {
                    parts.object = Some(element);
                }
            }
            name @ ("Predicate" | "SeekPredicateNew" | "SeekPredicates" | "ProbeResidual") => {
                if let Some(text) = scalar_string(element) {
                    let label = match name {
                        "Predicate" => "predicate",
                        "ProbeResidual" => "probe residual",
                        _ => "seek predicate",
                    };
                    parts.predicates.push((label.into(), text));
                }
            }
            _ => collect(element, parts, depth + 1, max_depth)?,
        }
    }
    Ok(())
}

/// The first `ScalarString` below `node`, without entering a RelOp.
fn scalar_string(node: Node<'_, '_>) -> Option<String> {
    node.descendants()
        .take(10_000)
        .take_while(|n| !(n.is_element() && n.tag_name().name() == "RelOp"))
        .find_map(|n| n.attribute("ScalarString"))
        .map(clip)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// One line per warning element: its name and attributes.
fn warning_texts(warnings: Node<'_, '_>) -> Vec<String> {
    let mut out = Vec::new();
    for attribute in warnings.attributes() {
        // `<Warnings NoJoinPredicate="true"/>` style flags.
        if attribute.value() == "true" || attribute.value() == "1" {
            out.push(attribute.name().to_owned());
        }
    }
    for element in warnings.children().filter(Node::is_element).take(64) {
        let attributes: Vec<String> = element
            .attributes()
            .take(8)
            .map(|a| format!("{}={}", a.name(), a.value()))
            .collect();
        let mut text = element.tag_name().name().to_owned();
        if !attributes.is_empty() {
            text.push_str(" (");
            text.push_str(&attributes.join(", "));
            text.push(')');
        }
        if element.tag_name().name() == "ColumnsWithNoStatistics" {
            let columns: Vec<&str> = element
                .descendants()
                .filter(|n| n.tag_name().name() == "ColumnReference")
                .filter_map(|n| n.attribute("Column"))
                .take(16)
                .collect();
            text.push_str(": ");
            text.push_str(&columns.join(", "));
        }
        out.push(clip(&text));
    }
    out
}

/// "missing index suggested by SQL Server (advisory; …): [db].[dbo].[T] equality (A) include (B)".
fn missing_indexes(missing: Node<'_, '_>) -> Vec<String> {
    let mut out = Vec::new();
    for group in missing
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "MissingIndexGroup")
        .take(32)
    {
        let impact = group.attribute("Impact").unwrap_or("?");
        for index in group
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "MissingIndex")
        {
            let table = ["Database", "Schema", "Table"]
                .iter()
                .filter_map(|a| index.attribute(*a))
                .collect::<Vec<_>>()
                .join(".");
            let mut text = format!(
                "missing index suggested by SQL Server (advisory; SQL Server estimates {impact}% impact; Sorite never creates it): {table}"
            );
            for columns in index
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "ColumnGroup")
            {
                let names: Vec<&str> = columns
                    .children()
                    .filter(|n| n.is_element())
                    .filter_map(|n| n.attribute("Name"))
                    .take(32)
                    .collect();
                text.push_str(&format!(
                    " {} ({})",
                    columns
                        .attribute("Usage")
                        .unwrap_or("columns")
                        .to_lowercase(),
                    names.join(", ")
                ));
            }
            out.push(clip(&text));
        }
    }
    out
}

fn clip(text: &str) -> String {
    clip_to(text, MAX_TEXT)
}

fn clip_to(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(max).collect();
    clipped.push('…');
    clipped
}
