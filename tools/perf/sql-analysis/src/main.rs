//! SQL analysis comparison harness (advisory measurements, not a test).
//!
//! Compares the `sorite.sql` lexer and analyser with sqlparser and
//! sqlformat on the same inputs: time, CPU and peak memory per call, on a
//! worker thread with the IDE's 2 MiB stack. Results and method:
//! docs/docs/roadmap/language-extensions-inspectors.md#sql-analyser-evidence.
//! Usage: see `run.sh`. Each binary variant is built from features, so the
//! stripped size of each can be compared.
#![allow(dead_code, unused)]
// The analyser's own sources, compiled in place (no copy). `keywords.rs`
// refers to `super::lexer`, which is the crate root here.
#[cfg(feature = "lexer")]
#[path = "../../../../extensions/languages/sql/src/analysis/lexer.rs"]
mod lexer;
#[cfg(feature = "lexer")]
#[path = "../../../../extensions/languages/sql/src/analysis/keywords.rs"]
mod keywords;
use std::time::Instant;

fn hwm() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let f = |k: &str| s.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse().ok()).unwrap_or(0);
    f("VmHWM:")
}
fn rss() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse().ok()).unwrap_or(0)
}
fn cpu_ms() -> f64 {
    // utime + stime from /proc/self/stat (clock ticks, 100 Hz)
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let rest = &s[s.rfind(')').unwrap() + 2..];
    let v: Vec<&str> = rest.split_whitespace().collect();
    (v[11].parse::<f64>().unwrap() + v[12].parse::<f64>().unwrap()) * 10.0
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mode = a.get(1).map(String::as_str).unwrap_or("idle");
    if mode == "idle" {
        println!("rss_kib={} hwm_kib={}", rss(), hwm());
        return;
    }
    let dialect = a[2].as_str();
    let text = std::fs::read_to_string(&a[3]).unwrap();
    let reps: usize = a.get(4).and_then(|r| r.parse().ok()).unwrap_or(1);
    let before = hwm();
    let cpu0 = cpu_ms();
    let mut times = Vec::new();
    let mut summary = String::new();
    for _ in 0..reps {
        let t = Instant::now();
        // As the IDE's analysis worker: a thread with the default 2 MiB stack.
        summary = std::thread::scope(|sc| std::thread::Builder::new().stack_size(2 << 20)
            .spawn_scoped(sc, || run(mode, dialect, &text)).unwrap().join()
            .unwrap_or_else(|_| "PANICKED".into()));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let cpu = cpu_ms() - cpu0;
    let first = times[0];
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{summary} first_ms={first:.2} min_ms={:.2} median_ms={:.2} cpu_ms_per_call={:.0} hwm_delta_kib={}",
        times[0], times[times.len()/2], cpu / reps as f64, hwm() - before);
}

fn run(mode: &str, dialect: &str, text: &str) -> String {
    match mode {
        #[cfg(feature = "lexer")]
        "lex" => {
            use lexer::*;
            let l = lex(text, Dialect::parse(dialect), LexLimits::DEFAULT, || true).unwrap();
            format!("tokens={} statements={} errors={} truncated={}", l.tokens.len(), l.statements.len(), l.errors.len(), l.truncated)
        }
        #[cfg(feature = "parser")]
        "parse" | "parse-split" => {
            use sqlparser::dialect::*;
            use sqlparser::parser::Parser;
            let d: Box<dyn Dialect> = match dialect {
                "postgresql" => Box::new(PostgreSqlDialect {}),
                "sqlserver" => Box::new(MsSqlDialect {}),
                "sqlite" => Box::new(SQLiteDialect {}),
                "mysql" => Box::new(MySqlDialect {}),
                _ => Box::new(GenericDialect {}),
            };
            if mode == "parse" {
                match Parser::parse_sql(d.as_ref(), text) {
                    Ok(s) => format!("statements={} errors=0", s.len()),
                    Err(e) => format!("statements=? errors=1 first_error={:?}", e.to_string()),
                }
            } else {
                // Statement by statement, split by the lexer (an analyser
                // would need some such recovery to report more than one error).
                #[cfg(feature = "lexer")]
                {
                    use lexer::*;
                    let l = lex(text, Dialect::parse(dialect), LexLimits::DEFAULT, || true).unwrap();
                    let mut errs = Vec::new();
                    for s in &l.statements {
                        if let Err(e) = Parser::parse_sql(d.as_ref(), &text[s.range.clone()]) {
                            errs.push(format!("[{}] {}", text[s.range.clone()].lines().next().unwrap_or(""), e));
                        }
                    }
                    return format!("statements={} errors={} details={:?}", l.statements.len(), errs.len(), errs);
                }
                #[allow(unreachable_code)]
                String::new()
            }
        }
        #[cfg(feature = "parser")]
        "tok" => {
            use sqlparser::dialect::*;
            use sqlparser::tokenizer::Tokenizer;
            let n = Tokenizer::new(&GenericDialect {}, text).tokenize_with_location().map(|v| v.len());
            format!("tokens={n:?}")
        }
        #[cfg(feature = "fmt")]
        "fmt" => {
            let o = sqlformat::FormatOptions::default();
            format!("bytes={}", sqlformat::format(text, &sqlformat::QueryParams::None, &o).len())
        }
        #[cfg(feature = "full")]
        "analyse" => {
            use ide_language_api::analysis::*;
            use ide_language_api::analysis::Analyser as _;
            let lang = ide_language_api::LanguageId::new("sql");
            let budget = AnalysisBudget::new(ide_language_api::provider::CancelToken::new(), std::time::Instant::now() + std::time::Duration::from_secs(600));
            let settings = vec![("dialect".to_owned(), dialect.to_owned())];
            let limits = AnalysisLimits::DEFAULT;
            let req = AnalysisRequest { language: &lang, revision: 1, text, settings: &settings, state: None, budget: &budget, limits: &limits };
            let r = ide_lang_sql::analysis::SqlAnalyser.analyse(&req).unwrap();
            format!("diagnostics={} outline={} folds={} truncated={}", r.diagnostics.len(), r.outline.len(), r.folds.len(), r.truncated)
        }
        #[cfg(feature = "full")]
        "format" => {
            use ide_language_api::analysis::*;
            use ide_language_api::analysis::Analyser as _;
            let lang = ide_language_api::LanguageId::new("sql");
            let budget = AnalysisBudget::new(ide_language_api::provider::CancelToken::new(), std::time::Instant::now() + std::time::Duration::from_secs(600));
            let settings = vec![("dialect".to_owned(), dialect.to_owned())];
            let limits = AnalysisLimits::DEFAULT;
            let req = AnalysisRequest { language: &lang, revision: 1, text, settings: &settings, state: None, budget: &budget, limits: &limits };
            match ide_lang_sql::analysis::SqlAnalyser.format(&req, None, FormatOptions { tab_size: 4, insert_spaces: true }) {
                Ok(FormatOutcome::Complete { edits: e }) => format!("complete edits={} replaced_bytes={}", e.len(), e.iter().map(|e| e.range.len()).sum::<usize>()),
                Ok(FormatOutcome::Partial { edits: e, skipped }) => format!("partial edits={} replaced_bytes={} skipped={}", e.len(), e.iter().map(|e| e.range.len()).sum::<usize>(), skipped.total),
                Ok(FormatOutcome::Unchanged) => "unchanged".to_owned(),
                Ok(FormatOutcome::Refused { reason, skipped }) => format!("refused: {reason} skipped={}", skipped.total),
                Err(e) => format!("error: {e}"),
            }
        }
        #[cfg(all(feature = "fmt", feature = "lexer"))]
        "fmtdiff" => {
            use lexer::*;
            let d = Dialect::parse(dialect);
            let sd = match d { Dialect::PostgreSql => sqlformat::Dialect::PostgreSql, Dialect::SqlServer => sqlformat::Dialect::SQLServer, _ => sqlformat::Dialect::Generic };
            let o = sqlformat::FormatOptions { dialect: sd, uppercase: None, lines_between_queries: 2, ..Default::default() };
            let l = lex(text, d, LexLimits::DEFAULT, || true).unwrap();
            let mut out = Vec::new();
            for st in &l.statements {
                let s = &text[st.range.clone()];
                let f = sqlformat::format(s, &sqlformat::QueryParams::None, &o);
                let a = lex(s, d, LexLimits::DEFAULT, || true).unwrap();
                let b = lex(&f, d, LexLimits::DEFAULT, || true).unwrap();
                let ta: Vec<_> = a.tokens.iter().map(|t| (t.kind, s[t.range.clone()].trim_end())).collect();
                let tb: Vec<_> = b.tokens.iter().map(|t| (t.kind, f[t.range.clone()].trim_end())).collect();
                if ta != tb {
                    let i = ta.iter().zip(&tb).position(|(x, y)| x != y).unwrap_or(ta.len().min(tb.len()));
                    out.push(format!("{:?} -> {:?}", &ta[i..(i + 3).min(ta.len())], &tb[i..(i + 3).min(tb.len())]));
                }
            }
            format!("statements={} changed={} {:?}", l.statements.len(), out.len(), out)
        }
        #[cfg(feature = "treesitter")]
        "treesitter" => {
            let mut p = tree_sitter::Parser::new();
            p.set_language(&tree_sitter_sequel::LANGUAGE.into()).unwrap();
            let tree = p.parse(text, None).unwrap();
            let mut errors = 0;
            let mut stack = vec![tree.root_node()];
            while let Some(n) = stack.pop() {
                if n.is_error() || n.is_missing() {
                    errors += 1;
                } else if n.has_error() {
                    for i in 0..n.child_count() {
                        stack.push(n.child(i as u32).unwrap());
                    }
                }
            }
            format!("error_nodes={errors}")
        }
        "noop" => format!("bytes={}", text.len()),
        _ => panic!("mode {mode} not built"),
    }
}
