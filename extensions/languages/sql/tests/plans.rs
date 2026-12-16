//! The plan inspector on real PostgreSQL 16 plans (captured with psql
//! from a local server, `tests/fixtures/pg16-*.json`), real SQL Server 2022
//! showplans (captured from a temporary Developer Edition container,
//! `tests/fixtures/mssql2022/`, see its README), and malformed or hostile
//! documents.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, Limits, MappingTarget, Probe,
};
use ide_contracts::runtime::CancelToken;
use ide_lang_sql::plan::{
    Engine, FINDINGS_KEY, PLAN_KEY, PlanNode, PlanProvider, TimeScope, read_plan,
};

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
    // Below a Gather the leader and one worker run at once: the operator's
    // elapsed time is their average, and its worker time is their sum.
    let timing = scan.timing.unwrap();
    assert_eq!(timing.scope, TimeScope::Inclusive);
    assert_eq!(timing.workers, Some(2));
    assert!((timing.worker_ms.unwrap() - timing.elapsed_ms * 2.0).abs() < 1e-9);
    // Above the Gather one process runs it.
    assert_eq!(root.timing.unwrap().workers, None);
    assert!(
        plan.statements[0]
            .facts
            .iter()
            .any(|(k, _)| k == "wall-clock execution time (ms)")
    );
}

#[test]
fn findings_rank_self_time_and_report_misestimates_from_the_plan() {
    let (inspection, plan, findings) =
        inspect("misestimate.json", fixture("pg16-analyze-misestimate.json"));
    assert_eq!(inspection.kind, "PostgreSQL execution plan");
    assert!(findings.contains("Most self time"), "{findings}");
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
    // Its time is the per-loop time PostgreSQL reports × its loops.
    let raw: serde_json::Value =
        serde_json::from_slice(&fixture("pg16-analyze-subplan.json")).unwrap();
    let mut stack = vec![&raw[0]["Plan"]];
    let mut checked = 0;
    while let Some(node) = stack.pop() {
        let loops = node["Actual Loops"].as_f64().unwrap();
        if loops > 1.0 {
            let per_loop = node["Actual Total Time"].as_f64().unwrap();
            let read = nodes
                .iter()
                .find(|n| {
                    n.operation == node["Node Type"].as_str().unwrap()
                        && n.executions == Some(loops)
                })
                .unwrap();
            assert!((read.timing.unwrap().elapsed_ms - per_loop * loops).abs() < 1e-6);
            checked += 1;
        }
        if let Some(children) = node["Plans"].as_array() {
            stack.extend(children);
        }
    }
    assert!(checked > 0);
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

const MSSQL: &str = "mssql2022";

fn mssql(name: &str) -> Vec<u8> {
    fixture(&format!("{MSSQL}/{name}"))
}

#[test]
fn a_sql_server_scan_plan_reads_objects_predicates_and_an_advisory_missing_index() {
    let plan = read_plan("q.sqlplan", &mssql("missing-index.actual.sqlplan")).unwrap();
    assert_eq!(plan.engine, Engine::SqlServer);
    assert!(plan.actual);
    let statement = &plan.statements[0];
    assert!(
        statement
            .facts
            .contains(&("wall-clock elapsed (ms)".into(), "46".into()))
    );
    assert!(
        statement.notes[0].starts_with(
            "missing index suggested by SQL Server (advisory; SQL Server estimates 89.7694% impact; Sorite never creates it)"
        ),
        "{:?}",
        statement.notes
    );
    let nodes = all_nodes(statement.root.as_ref().unwrap());
    let orders = nodes
        .iter()
        .find(|n| n.operation == "Clustered Index Scan")
        .unwrap();
    assert_eq!(
        orders.target.as_deref(),
        Some("[PlanFixtures].[dbo].[Orders] [o]")
    );
    assert_eq!(orders.estimated_rows, Some(7919.43));
    assert_eq!(orders.actual_rows, Some(3456.0));
    assert!(
        orders
            .details
            .iter()
            .any(|(k, v)| k == "predicate" && v.contains("[Status]=(3)"))
    );
    let (inspection, _, findings) = inspect("q.sqlplan", mssql("missing-index.actual.sqlplan"));
    assert_eq!(inspection.kind, "SQL Server execution plan");
    assert!(findings.contains("Most self cost (estimated):"));
    assert!(findings.contains("advisory"), "{findings}");
}

#[test]
fn a_sql_server_key_lookup_counts_rows_per_execution() {
    let plan = read_plan("q.sqlplan", &mssql("seek-lookup.actual.sqlplan")).unwrap();
    let nodes = all_nodes(plan.statements[0].root.as_ref().unwrap());
    let seek = nodes.iter().find(|n| n.operation == "Index Seek").unwrap();
    assert_eq!(seek.index.as_deref(), Some("[IX_Orders_Customer]"));
    assert_eq!(seek.actual_rows, Some(12.0));
    // The lookup into the clustered index runs once per row the seek found.
    let lookup = nodes
        .iter()
        .find(|n| n.operation == "Clustered Index Seek")
        .unwrap();
    assert_eq!(lookup.executions, Some(12.0));
    assert_eq!(lookup.actual_rows, Some(1.0));
    assert!(nodes.iter().any(|n| n.operation == "Nested Loops"));
}

#[test]
fn a_sql_server_sort_spill_is_reported_from_the_engine_warning() {
    let plan = read_plan("q.sqlplan", &mssql("sort-spill.actual.sqlplan")).unwrap();
    let nodes = all_nodes(plan.statements[0].root.as_ref().unwrap());
    let sort = nodes.iter().find(|n| n.operation == "Sort").unwrap();
    assert!(sort.warnings.iter().any(|w| w.starts_with("SpillToTempDb")));
    assert!(
        sort.warnings
            .iter()
            .any(|w| w.starts_with("SortSpillDetails"))
    );
    // Batch mode: the sort's time is its own, not its subtree's.
    assert_eq!(sort.timing.unwrap().scope, TimeScope::Exclusive);
    let (_, _, findings) = inspect("q.sqlplan", mssql("sort-spill.actual.sqlplan"));
    assert!(findings.contains("SpillToTempDb"), "{findings}");
    assert!(findings.contains("MemoryGrantWarning"), "{findings}");
}

#[test]
fn a_parallel_sql_server_plan_keeps_wall_clock_thread_and_worker_time_apart() {
    let plan = read_plan("q.sqlplan", &mssql("join-aggregate.actual.sqlplan")).unwrap();
    let statement = &plan.statements[0];
    let fact = |key: &str| -> f64 {
        statement
            .facts
            .iter()
            .find(|(k, _)| k == key)
            .unwrap()
            .1
            .parse()
            .unwrap()
    };
    // CPU summed over four threads legitimately exceeds the wall clock.
    assert_eq!(fact("wall-clock elapsed (ms)"), 80.0);
    assert_eq!(fact("CPU across workers (ms)"), 268.0);
    let root = statement.root.as_ref().unwrap();
    assert_eq!(root.operation, "Parallelism");
    assert_eq!(root.timing.unwrap().scope, TimeScope::Inclusive);
    let nodes = all_nodes(root);
    let scan = nodes
        .iter()
        .find(|n| n.target.as_deref() == Some("[PlanFixtures].[dbo].[OrderLines] [l]"))
        .unwrap();
    let timing = scan.timing.unwrap();
    assert_eq!(timing.scope, TimeScope::Exclusive);
    assert_eq!(timing.workers, Some(4));
    assert!(timing.worker_ms.unwrap() >= timing.elapsed_ms);
    // The estimate covers the whole branch, so the actual rows of all four
    // threads are compared with it, not one thread's.
    let products = nodes
        .iter()
        .find(|n| n.target.as_deref() == Some("[PlanFixtures].[dbo].[Products] [p]"))
        .unwrap();
    assert_eq!(products.estimated_rows, Some(5000.0));
    assert_eq!(products.actual_rows, Some(5000.0));
    let (inspection, text, findings) = inspect("q.sqlplan", mssql("join-aggregate.actual.sqlplan"));
    assert!(text.contains("ms own (batch mode)"), "{text}");
    assert!(text.contains("worker time over 4 threads"), "{text}");
    assert!(
        inspection
            .summary
            .iter()
            .any(|(k, v)| k == "times" && v.starts_with("row mode times include"))
    );
    assert!(!findings.contains("Products"), "{findings}");
    // The statement text is its own SQL document.
    let input = ArtifactInput::new("q.sqlplan", mssql("join-aggregate.actual.sqlplan"));
    let sql = PlanProvider::new()
        .document(&input, "statement-1", &budget())
        .unwrap();
    assert_eq!(sql.language.as_deref(), Some("sql"));
    assert!(sql.text.starts_with("SELECT c.Region"));
}

#[test]
fn estimated_plans_never_show_milliseconds() {
    let mut names: Vec<String> = vec!["pg16-estimated-cte.json".into()];
    for q in [
        "join-aggregate",
        "missing-index",
        "seek-lookup",
        "sort-spill",
    ] {
        names.push(format!("{MSSQL}/{q}.estimated.sqlplan"));
    }
    for name in names {
        let bytes = fixture(&name);
        let plan = read_plan(&name, &bytes).unwrap();
        assert!(!plan.actual, "{name}");
        let (inspection, text, findings) = inspect(&name, bytes);
        for document in [&text, &findings] {
            assert!(
                !document
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                    .collect::<Vec<_>>()
                    .windows(2)
                    .any(|w| w[0].parse::<f64>().is_ok() && w[1] == "ms"),
                "{name}: {document}"
            );
        }
        assert!(
            inspection
                .summary
                .iter()
                .any(|(k, v)| k == "times" && v.starts_with("none"))
        );
        assert!(findings.contains("Most self cost (estimated):"), "{name}");
    }
}

#[test]
fn a_utf16_showplan_as_ssms_saves_it_reads_the_same() {
    let text = String::from_utf8(mssql("join-aggregate.actual.sqlplan")).unwrap();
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
    for name in [
        "pg16-analyze-join.json",
        "mssql2022/join-aggregate.actual.sqlplan",
    ] {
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

/// Self values ("self N ms" or "self cost N") read back from the plan text.
fn self_values(text: &str) -> Vec<f64> {
    text.lines()
        .filter(|l| l.trim_start().starts_with("-> "))
        .filter_map(|l| {
            let (_, rest) = l
                .split_once("self cost ")
                .or_else(|| l.split_once("· self "))?;
            rest.split([' ', '·']).next()?.parse::<f64>().ok()
        })
        .collect()
}

fn parallel(plan: &ide_lang_sql::plan::Plan) -> bool {
    plan.statements
        .iter()
        .filter_map(|s| s.root.as_ref())
        .flat_map(all_nodes)
        .any(|n| n.timing.is_some_and(|t| t.workers.is_some()))
}

#[test]
fn serial_self_values_partition_the_statement_without_double_counting_ctes() {
    // Only where the figures cannot overlap: serial timed plans, and
    // estimated costs, which the engines build up additively. Parallel
    // times overlap and are checked separately.
    //
    // Timed CTE: the CTE's plan runs inside the CTE scan, so it is not
    // subtracted from the operator it hangs under, and the scan gives up
    // the CTE's time.
    let mut names: Vec<String> = [
        "pg16-analyze-cte.json",
        "pg16-analyze-subplan.json",
        "pg16-estimated-cte.json",
    ]
    .map(String::from)
    .to_vec();
    for q in [
        "join-aggregate",
        "missing-index",
        "seek-lookup",
        "sort-spill",
    ] {
        names.push(format!("{MSSQL}/{q}.estimated.sqlplan"));
    }
    for name in names {
        let bytes = fixture(&name);
        let plan = read_plan(&name, &bytes).unwrap();
        assert!(!parallel(&plan), "{name}");
        let root = plan.statements[0].root.as_ref().unwrap();
        let total = if plan.actual && plan.engine == Engine::PostgreSql {
            root.timing.unwrap().elapsed_ms
        } else {
            root.cost.unwrap()
        };
        let (_, text, _) = inspect(&name, bytes);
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
    assert!(scan.contains("· self "), "{scan}");
    assert!(definition > 0);
}

#[test]
fn parallel_times_are_labelled_as_overlapping_and_never_shown_as_shares() {
    for name in ["pg16-analyze-join.json", "pg16-analyze-misestimate.json"] {
        let plan = read_plan(name, &fixture(name)).unwrap();
        assert!(parallel(&plan), "{name}");
        for node in all_nodes(plan.statements[0].root.as_ref().unwrap()) {
            if let Some(t) = node.timing
                && let (Some(worker), Some(n)) = (t.worker_ms, t.workers)
            {
                assert!((worker - t.elapsed_ms * f64::from(n)).abs() < 1e-6);
            }
        }
        let (_, text, findings) = inspect(name, fixture(name));
        assert!(text.contains("(average per process)"), "{text}");
        assert!(
            findings.contains("approximate: parallel workers overlap"),
            "{findings}"
        );
        assert!(!findings.contains("% of the total"), "{findings}");
    }
}
