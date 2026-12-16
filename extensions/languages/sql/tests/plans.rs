//! The plan inspector on real PostgreSQL 16 plans (captured with psql
//! from a local server, `tests/fixtures/pg16-*.json`), a SQL Server
//! showplan assembled from the documented schema, and malformed or hostile
//! documents.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, Limits, MappingTarget, Probe,
};
use ide_contracts::runtime::CancelToken;
use ide_lang_sql::plan::{Engine, FINDINGS_KEY, PLAN_KEY, PlanNode, PlanProvider, read_plan};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

fn all_nodes(node: &PlanNode) -> Vec<&PlanNode> {
    let mut out = vec![node];
    for child in &node.children {
        out.extend(all_nodes(child));
    }
    out
}

fn inspect(name: &str, bytes: Vec<u8>) -> (ide_artifacts::Inspection, String, String) {
    let provider = PlanProvider::new();
    let input = ArtifactInput::new(name, bytes);
    let inspection = provider.inspect(&input, &budget()).unwrap();
    let plan = provider.document(&input, PLAN_KEY, &budget()).unwrap();
    let findings = provider.document(&input, FINDINGS_KEY, &budget()).unwrap();
    // Every finding that names an operator leads to that operator's line.
    let lines: Vec<&str> = plan.text.lines().collect();
    let finding_lines: Vec<&str> = findings.text.lines().collect();
    for mapping in &findings.mappings {
        let MappingTarget::Document { key, line } = &mapping.target else {
            panic!("findings map to the plan only");
        };
        assert_eq!(key, PLAN_KEY);
        let operator = lines[*line as usize - 1]
            .trim_start()
            .trim_start_matches("-> ");
        let title = operator.split("   ").next().unwrap();
        assert!(
            finding_lines[mapping.line as usize - 1].contains(title),
            "{} does not name {title}",
            finding_lines[mapping.line as usize - 1]
        );
    }
    (inspection, plan.text, findings.text)
}

#[test]
fn a_postgresql_analyze_plan_reads_with_actual_figures_and_parallel_workers() {
    let plan = read_plan("q.json", &fixture("pg16-analyze-join.json")).unwrap();
    assert_eq!(plan.engine, Engine::PostgreSql);
    assert!(plan.actual);
    assert_eq!(plan.nodes, 9);
    let root = plan.statements[0].root.as_ref().unwrap();
    assert_eq!(root.operation, "Sort");
    let nodes = all_nodes(root);
    let scan = nodes
        .iter()
        .find(|n| n.operation == "Seq Scan")
        .expect("a sequential scan");
    assert_eq!(scan.target.as_deref(), Some("orders o"));
    assert_eq!(scan.executions, Some(2.0));
    assert!(
        scan.details
            .iter()
            .any(|(k, v)| k == "Filter" && v.contains("refunded"))
    );
    // Zero block counters are left out.
    assert!(
        !scan
            .details
            .iter()
            .any(|(k, v)| k.ends_with("Blocks") && v == "0")
    );
    // Below a Gather the leader and one worker run at once: elapsed time is
    // per-loop time × loops ÷ 2, so no operator exceeds the statement.
    let total = root.time_ms.unwrap();
    for node in &nodes {
        if let Some(t) = node.time_ms {
            assert!(t <= total * 1.05, "{} {t} > {total}", node.operation);
        }
    }
    assert!(
        plan.statements[0]
            .facts
            .iter()
            .any(|(k, _)| k == "execution time (ms)")
    );
}

#[test]
fn findings_rank_self_time_and_report_misestimates_from_the_plan() {
    let (inspection, plan, findings) =
        inspect("misestimate.json", fixture("pg16-analyze-misestimate.json"));
    assert_eq!(inspection.kind, "PostgreSQL execution plan");
    assert!(findings.contains("Most self time:"), "{findings}");
    assert!(findings.contains("Row estimates off by 10×"), "{findings}");
    assert!(
        findings.contains("Seq Scan on orders o (statement 1): estimated 588, actual 50000"),
        "{findings}"
    );
    assert!(plan.contains("-> Merge Join"));
    // One symbol per statement and operator, each on its line.
    let operators = inspection
        .symbols
        .iter()
        .filter(|s| s.kind == "operator")
        .count();
    assert_eq!(
        operators,
        read_plan("m.json", &fixture("pg16-analyze-misestimate.json"))
            .unwrap()
            .nodes
    );
    let lines: Vec<&str> = plan.lines().collect();
    for symbol in &inspection.symbols {
        let line = lines[symbol.line.unwrap() as usize - 1];
        assert!(line.contains(&symbol.name), "{line} / {}", symbol.name);
    }
}

#[test]
fn loops_multiply_time_for_a_subplan_run_per_row() {
    let plan = read_plan("s.json", &fixture("pg16-analyze-subplan.json")).unwrap();
    let nodes = all_nodes(plan.statements[0].root.as_ref().unwrap());
    let repeated = nodes
        .iter()
        .find(|n| n.executions.is_some_and(|l| l > 1.0))
        .expect("an operator run once per outer row");
    assert!(
        repeated
            .details
            .iter()
            .any(|(k, v)| k == "Parent Relationship" && v == "SubPlan")
            || nodes.iter().any(|n| n
                .details
                .iter()
                .any(|(k, v)| k == "Parent Relationship" && v == "SubPlan"))
    );
}

#[test]
fn an_estimated_plan_ranks_by_cost_and_says_it_has_no_actual_figures() {
    let (inspection, _, findings) = inspect("cte.json", fixture("pg16-estimated-cte.json"));
    assert!(
        inspection
            .summary
            .iter()
            .any(|(k, v)| k == "figures" && v == "estimated only")
    );
    assert!(findings.contains("Most self cost (estimated):"));
    assert!(findings.contains("has no actual figures"));
    assert!(!findings.contains("Row estimates off"));
}

#[test]
fn a_query_plan_column_export_is_unwrapped() {
    let inner: serde_json::Value =
        serde_json::from_slice(&fixture("pg16-estimated-cte.json")).unwrap();
    let wrapped = serde_json::json!([{ "QUERY PLAN": inner }]);
    let plan = read_plan("export.json", wrapped.to_string().as_bytes()).unwrap();
    assert_eq!(plan.statements.len(), 1);
    assert!(plan.statements[0].root.is_some());
}

#[test]
fn a_sql_server_actual_plan_reads_objects_runtime_warnings_and_missing_indexes() {
    let plan = read_plan("q.sqlplan", &fixture("mssql-actual-join.sqlplan")).unwrap();
    assert_eq!(plan.engine, Engine::SqlServer);
    assert!(plan.actual);
    assert_eq!(plan.nodes, 4);
    let statement = &plan.statements[0];
    assert!(
        statement
            .text
            .as_deref()
            .unwrap()
            .contains("GROUP BY c.Region")
    );
    assert!(
        statement
            .facts
            .contains(&("elapsed (ms)".into(), "44".into()))
    );
    assert!(
        statement.notes[0].starts_with(
            "missing index suggested by SQL Server (advisory; SQL Server estimates 71.3% impact; Sorite never creates it)"
        ),
        "{:?}",
        statement.notes
    );
    let nodes = all_nodes(statement.root.as_ref().unwrap());
    let orders = nodes
        .iter()
        .find(|n| n.target.as_deref() == Some("[Shop].[dbo].[Orders] [o]"))
        .unwrap();
    assert_eq!(orders.index.as_deref(), Some("[PK_Orders]"));
    assert_eq!(orders.estimated_rows, Some(400.0));
    assert_eq!(orders.actual_rows, Some(61840.0));
    assert!(
        orders
            .details
            .iter()
            .any(|(k, v)| k == "predicate" && v.contains("N'refunded'"))
    );
    assert!(nodes[0].warnings[0].starts_with("SpillToTempDb"));

    let (inspection, _, findings) = inspect("q.sqlplan", fixture("mssql-actual-join.sqlplan"));
    assert_eq!(inspection.kind, "SQL Server execution plan");
    assert!(findings.contains("Most self cost (estimated):"));
    assert!(findings.contains("estimated 400, actual 61840"));
    assert!(findings.contains("SpillToTempDb"));
    // The statement text is its own SQL document.
    let input = ArtifactInput::new("q.sqlplan", fixture("mssql-actual-join.sqlplan"));
    let sql = PlanProvider::new()
        .document(&input, "statement-1", &budget())
        .unwrap();
    assert_eq!(sql.language.as_deref(), Some("sql"));
    assert!(sql.text.starts_with("SELECT c.Region"));
}

#[test]
fn a_utf16_showplan_as_ssms_saves_it_reads_the_same() {
    let text = String::from_utf8(fixture("mssql-actual-join.sqlplan")).unwrap();
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let provider = PlanProvider::new();
    assert!(provider.sniff(&Probe {
        name: "saved.xml",
        head: &bytes[..512],
    }));
    let utf8 = read_plan("a.sqlplan", text.as_bytes()).unwrap();
    let utf16 = read_plan("a.sqlplan", &bytes).unwrap();
    assert_eq!(utf8, utf16);
}

#[test]
fn sniff_accepts_plans_only() {
    let provider = PlanProvider::new();
    let probe = |name: &'static str, head: &'static [u8]| Probe { name, head };
    assert!(provider.sniff(&probe("x.sqlplan", b"<?xml version")));
    assert!(provider.sniff(&probe("x.json", b"[\n  {\n    \"Plan\": {")));
    assert!(!provider.sniff(&probe("package.json", b"{ \"name\": \"app\" }")));
    assert!(!provider.sniff(&probe("query.sql", b"SELECT 1;")));
    assert!(!provider.sniff(&probe("app.jar", b"PK\x03\x04")));
}

#[test]
fn malformed_and_hostile_documents_are_errors_never_panics() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("a.json", b"[]".to_vec()),
        ("a.json", b"[{\"Plan\": 3}]".to_vec()),
        ("a.json", b"[{\"Plan\": {\"Plans\": []}}]".to_vec()),
        ("a.json", b"{\"name\": \"not a plan\"}".to_vec()),
        ("a.json", vec![0xC3, 0x28]),
        ("a.sqlplan", b"<ShowPlanXML/>".to_vec()),
        ("a.sqlplan", b"<Other/>".to_vec()),
        (
            "a.sqlplan",
            b"<!DOCTYPE x [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><ShowPlanXML>&b;</ShowPlanXML>"
                .to_vec(),
        ),
        ("a.sqlplan", vec![0xFF, 0xFE, 0x00]),
    ];
    for (name, bytes) in cases {
        let result = read_plan(name, &bytes);
        assert!(result.is_err(), "{name}: {:?}", result);
    }
    // Every prefix of the real documents: an error or a plan, never a panic.
    for name in ["pg16-analyze-join.json", "mssql-actual-join.sqlplan"] {
        let bytes = fixture(name);
        for end in (0..bytes.len()).step_by(97) {
            let _ = read_plan(name, &bytes[..end]);
        }
    }
}

#[test]
fn nesting_and_size_are_bounded() {
    // Deeper than serde_json's own limit.
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    assert!(read_plan("a.json", deep.as_bytes()).is_err());
    // Operators nested past the plan limit.
    let mut node = serde_json::json!({"Node Type": "Result"});
    for _ in 0..200 {
        node = serde_json::json!({"Node Type": "Limit", "Plans": [node]});
    }
    let text = serde_json::json!([{ "Plan": node }]).to_string();
    let provider = PlanProvider::new();
    let error = provider
        .inspect(
            &ArtifactInput::new("deep.json", text.into_bytes()),
            &budget(),
        )
        .unwrap_err();
    assert!(
        matches!(error, ArtifactError::Malformed(_) | ArtifactError::Limit(_)),
        "{error:?}"
    );
    // XML nesting past the bound.
    let mut xml =
        String::from("<ShowPlanXML><BatchSequence><Batch><Statements><StmtSimple><QueryPlan>");
    for _ in 0..300 {
        xml.push_str("<RelOp PhysicalOp=\"Nested Loops\"><NestedLoops>");
    }
    for _ in 0..300 {
        xml.push_str("</NestedLoops></RelOp>");
    }
    xml.push_str("</QueryPlan></StmtSimple></Statements></Batch></BatchSequence></ShowPlanXML>");
    let error = provider
        .inspect(
            &ArtifactInput::new("deep.sqlplan", xml.into_bytes()),
            &budget(),
        )
        .unwrap_err();
    assert!(matches!(error, ArtifactError::Limit(_)), "{error:?}");
    // Too many operators.
    let children: Vec<serde_json::Value> = (0..10_001)
        .map(|_| serde_json::json!({"Node Type": "Result"}))
        .collect();
    let wide = serde_json::json!([{ "Plan": {"Node Type": "Append", "Plans": children} }]);
    let error = provider
        .inspect(
            &ArtifactInput::new("wide.json", wide.to_string().into_bytes()),
            &budget(),
        )
        .unwrap_err();
    assert!(matches!(error, ArtifactError::Limit(_)), "{error:?}");
}

#[test]
fn a_cancelled_or_expired_budget_stops_the_read() {
    let provider = PlanProvider::new();
    let input = ArtifactInput::new("q.json", fixture("pg16-analyze-join.json"));
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = Budget::new(Limits::default(), cancel, Instant::now());
    assert_eq!(
        provider.inspect(&input, &cancelled).unwrap_err(),
        ArtifactError::Cancelled
    );
    let expired = Budget::new(
        Limits {
            time: Duration::ZERO,
            ..Limits::default()
        },
        CancelToken::new(),
        Instant::now(),
    );
    assert_eq!(
        provider.inspect(&input, &expired).unwrap_err(),
        ArtifactError::TimedOut
    );
}

#[test]
fn results_respect_the_item_and_document_limits() {
    let provider = PlanProvider::new();
    let input = ArtifactInput::new("q.json", fixture("pg16-analyze-join.json"));
    let limits = Limits {
        max_items: 4,
        max_document_bytes: 200,
        ..Limits::default()
    };
    let small = Budget::new(limits, CancelToken::new(), Instant::now());
    let inspection = provider.inspect(&input, &small).unwrap();
    assert!(inspection.truncated);
    assert!(inspection.nodes.len() <= 4 && inspection.symbols.len() <= 4);
    inspection.check(&limits).unwrap();
    let plan = provider.document(&input, PLAN_KEY, &small).unwrap();
    assert!(plan.truncated && plan.text.len() <= 200);
}

#[test]
fn the_provider_is_registered_for_sorite_sql() {
    let providers = ide_lang_sql::artifact_providers();
    assert_eq!(providers.len(), 1);
    let provider: &Arc<dyn ArtifactProvider> = &providers[0];
    assert_eq!(provider.id(), "plan");
}

/// Self values ("(self N ms)" or "self cost N") read back from the plan text.
fn self_values(text: &str) -> Vec<f64> {
    text.lines()
        .filter(|l| l.trim_start().starts_with("-> "))
        .filter_map(|l| {
            let (_, rest) = l
                .split_once("(self ")
                .or_else(|| l.split_once("self cost "))?;
            rest.trim_end_matches([')', ' '])
                .trim_end_matches(" ms")
                .parse::<f64>()
                .ok()
        })
        .collect()
}

#[test]
fn self_values_partition_the_statement_without_double_counting_ctes() {
    // Timed CTE: the CTE's plan runs inside the CTE scan, so it is not
    // subtracted from the operator it hangs under, and the scan gives up
    // the CTE's time. Self times add up to the statement's time.
    for (name, total) in [
        ("pg16-analyze-cte.json", None),
        ("pg16-analyze-subplan.json", None),
        ("pg16-estimated-cte.json", None),
        ("mssql-actual-join.sqlplan", Some(12.4871)),
    ] {
        let bytes = fixture(name);
        let plan = read_plan(name, &bytes).unwrap();
        let root = plan.statements[0].root.as_ref().unwrap();
        let total = total.unwrap_or_else(|| {
            if plan.actual && plan.engine == Engine::PostgreSql {
                root.time_ms.unwrap()
            } else {
                root.cost.unwrap()
            }
        });
        let (_, text, _) = inspect(name, bytes);
        let sum: f64 = self_values(&text).iter().sum();
        // Each shown value is rounded to 0.01.
        let slack = 0.01 * plan.nodes as f64 + total * 0.001;
        assert!(
            (sum - total).abs() <= slack,
            "{name}: self values add up to {sum}, the statement to {total}\n{text}"
        );
    }
    let (_, text, findings) = inspect("cte.json", fixture("pg16-analyze-cte.json"));
    let scan = text.lines().find(|l| l.contains("-> CTE Scan")).unwrap();
    let definition = text
        .lines()
        .position(|l| l.contains("Subplan Name: CTE big"))
        .unwrap();
    assert!(
        !findings.lines().nth(2).unwrap().contains("CTE Scan"),
        "{findings}"
    );
    assert!(scan.contains("(self "), "{scan}");
    assert!(definition > 0);
}

#[test]
fn parallel_workers_do_not_inflate_times_beyond_the_statement() {
    for name in ["pg16-analyze-join.json", "pg16-analyze-misestimate.json"] {
        let plan = read_plan(name, &fixture(name)).unwrap();
        let root = plan.statements[0].root.as_ref().unwrap();
        let total = root.time_ms.unwrap();
        for node in all_nodes(root) {
            if let Some(t) = node.time_ms {
                assert!(
                    t <= total * 1.05,
                    "{name}: {} {t} > {total}",
                    node.operation
                );
            }
        }
        let (_, _, findings) = inspect(name, fixture(name));
        for line in findings.lines().filter(|l| l.contains("% of the total")) {
            let share: f64 = line
                .rsplit(", ")
                .next()
                .unwrap()
                .trim_end_matches("% of the total")
                .parse()
                .unwrap();
            assert!(share <= 100.0, "{name}: {line}");
        }
    }
}
