use std::time::{Duration, Instant};

use ide_language_api::LanguageId;
use ide_language_api::analysis::{
    AnalysisBudget, AnalysisError, AnalysisLimits, AnalysisRequest, AnalysisResult, FoldKind,
    FormatOptions, FormatOutcome, TextEdit,
};
use ide_language_api::provider::CancelToken;

use super::lexer::{Dialect, Kind, LexLimits, lex};
use super::{Analyser, SqlAnalyser};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dialects");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}.sql")).unwrap()
}

struct Call {
    language: LanguageId,
    settings: Vec<(String, String)>,
    budget: AnalysisBudget,
    limits: AnalysisLimits,
}

fn call(dialect: &str) -> Call {
    Call {
        language: LanguageId::new("sql"),
        settings: vec![("dialect".into(), dialect.into())],
        budget: AnalysisBudget::new(CancelToken::new(), Instant::now() + Duration::from_secs(30)),
        limits: AnalysisLimits::DEFAULT,
    }
}

impl Call {
    fn request<'a>(&'a self, text: &'a str) -> AnalysisRequest<'a> {
        AnalysisRequest {
            language: &self.language,
            revision: 1,
            text,
            settings: &self.settings,
            state: None,
            budget: &self.budget,
            limits: &self.limits,
        }
    }
}

fn analyse(dialect: &str, text: &str) -> AnalysisResult {
    let c = call(dialect);
    SqlAnalyser.analyse(&c.request(text)).unwrap()
}

fn codes(dialect: &str, text: &str) -> Vec<String> {
    analyse(dialect, text)
        .diagnostics
        .into_iter()
        .map(|d| d.code.unwrap())
        .collect()
}

fn names(result: &AnalysisResult) -> Vec<String> {
    result.outline.iter().map(|o| o.name.clone()).collect()
}

fn apply(text: &str, edits: &[TextEdit]) -> String {
    let mut out = text.to_owned();
    for e in edits.iter().rev() {
        out.replace_range(e.range.clone(), &e.text);
    }
    out
}

/// The edits of an outcome (none when unchanged or refused).
fn edits_of(outcome: FormatOutcome) -> Vec<TextEdit> {
    match outcome {
        FormatOutcome::Complete { edits } | FormatOutcome::Partial { edits, .. } => edits,
        FormatOutcome::Unchanged | FormatOutcome::Refused { .. } => Vec::new(),
    }
}

fn outcome(dialect: &str, text: &str) -> FormatOutcome {
    let c = call(dialect);
    let options = FormatOptions {
        tab_size: 4,
        insert_spaces: true,
    };
    SqlAnalyser.format(&c.request(text), None, options).unwrap()
}

/// The formatted text, or the reason it was refused.
fn format(dialect: &str, text: &str) -> Result<String, String> {
    match outcome(dialect, text) {
        FormatOutcome::Refused { reason, .. } => Err(reason),
        other => Ok(apply(text, &edits_of(other))),
    }
}

#[test]
fn valid_samples_of_each_dialect_have_no_diagnostics() {
    for (file, dialect) in [
        ("postgresql", "postgresql"),
        ("sqlserver", "sqlserver"),
        ("sqlite", "sqlite"),
        ("mysql", "mysql"),
    ] {
        let text = fixture(file);
        let result = analyse(dialect, &text);
        assert!(
            result.diagnostics.is_empty(),
            "{file}: {:?}",
            result
                .diagnostics
                .iter()
                .map(|d| (&text[d.range.clone()], &d.message))
                .collect::<Vec<_>>()
        );
        assert!(!result.truncated);
    }
}

#[test]
fn statement_boundaries_follow_the_dialect() {
    let pg = analyse("postgresql", &fixture("postgresql"));
    assert_eq!(
        names(&pg),
        [
            "app",
            "app.users",
            "users_email",
            "app.touch",
            "DO",
            "SELECT",
            "SELECT",
            "app.users",
            "WITH",
            "BEGIN",
            "app.users",
            "COMMIT",
            "SELECT",
            "SELECT"
        ]
    );
    let mssql = analyse("sqlserver", &fixture("sqlserver"));
    assert_eq!(
        names(&mssql),
        [
            "SET",
            "dbo.[Order Lines]",
            "dbo.AddLine",
            "DECLARE",
            "SELECT",
            "dbo.[Order Lines]"
        ]
    );
    let add = &mssql.outline[2];
    assert_eq!(add.detail.as_deref(), Some("CREATE PROCEDURE"));
    assert_eq!(add.kind, 12);
    let sqlite = analyse("sqlite", &fixture("sqlite"));
    assert_eq!(
        names(&sqlite),
        [
            "PRAGMA",
            "notes",
            "notes_touch",
            "BEGIN",
            "notes",
            "COMMIT",
            "SELECT",
            "SELECT",
            "EXPLAIN"
        ]
    );
    let mysql = analyse("mysql", &fixture("mysql"));
    assert_eq!(
        names(&mysql),
        [
            "`orders`",
            "SELECT",
            "add_order",
            "CALL",
            "SELECT",
            "orders"
        ]
    );
}

#[test]
fn lexical_errors_are_reported_where_they_start() {
    assert_eq!(codes("generic", "SELECT 'abc"), ["unterminated-string"]);
    assert_eq!(
        codes("generic", "SELECT 1 /* open"),
        ["unterminated-comment"]
    );
    assert_eq!(
        codes("postgresql", "SELECT \"name"),
        ["unterminated-identifier"]
    );
    assert_eq!(
        codes("sqlserver", "SELECT [name"),
        ["unterminated-identifier"]
    );
    assert_eq!(
        codes("postgresql", "SELECT $x$ body"),
        ["unterminated-string"]
    );
    assert_eq!(
        codes("generic", "SELECT (1 + 2;\nSELECT 3;"),
        ["unclosed-paren"]
    );
    assert_eq!(codes("generic", "SELECT 1);"), ["unmatched-paren"]);
    // The error after an unclosed `(` does not hide the next statement.
    let r = analyse("generic", "SELECT (1;\nINSERT INTO t VALUES (2);");
    assert_eq!(names(&r), ["SELECT", "t"]);
    // Dialect matters: nested comments close in PostgreSQL, not in MySQL.
    assert!(codes("postgresql", "/* a /* b */ c */ SELECT 1").is_empty());
    assert!(codes("mysql", "/* a /* b */ SELECT 1").is_empty());
    assert_eq!(
        codes("postgresql", "/* a /* b */ SELECT 1"),
        ["unterminated-comment"]
    );
    // Backslash escapes only in MySQL.
    assert!(codes("mysql", r"SELECT 'it\'s'").is_empty());
    assert_eq!(
        codes("postgresql", r"SELECT 'it\'s'"),
        ["unterminated-string"]
    );
    // Messages never claim a syntax check, and say they are lexical.
    for d in analyse("generic", "SELECT 'x").diagnostics {
        assert!(!d.message.to_lowercase().contains("syntax"));
        assert!(d.message.starts_with("Lexical: "), "{}", d.message);
    }
}

#[test]
fn incomplete_statements_are_not_errors() {
    // The lexer knows no grammar: half-typed SQL is not reported.
    for text in [
        "SELECT",
        "SELECT * FROM",
        "INSERT INTO t (a, b) VALUES",
        "CREATE TABLE",
    ] {
        assert!(codes("generic", text).is_empty(), "{text}");
    }
}

#[test]
fn folds_cover_statements_and_comment_runs() {
    let text = "-- a\n-- b\nSELECT 1,\n  2;\n/* one\n two */\nSELECT 3;\n-- single\nSELECT 4;";
    let r = analyse("generic", text);
    let folds: Vec<_> = r
        .folds
        .iter()
        .map(|f| (&text[f.range.clone()], f.kind))
        .collect();
    assert_eq!(
        folds,
        [
            ("-- a\n-- b", Some(FoldKind::Comment)),
            ("SELECT 1,\n  2", Some(FoldKind::Region)),
            ("/* one\n two */", Some(FoldKind::Comment)),
        ]
    );
}

#[test]
fn completion_offers_keywords_outside_literals_in_the_typed_case() {
    let c = call("postgresql");
    let complete = |text: &str| {
        SqlAnalyser
            .complete(&c.request(text), text.len())
            .unwrap()
            .into_iter()
            .map(|i| i.insert)
            .collect::<Vec<_>>()
    };
    assert!(complete("sel").contains(&"select".to_owned()));
    assert!(complete("SEL").contains(&"SELECT".to_owned()));
    assert!(complete("SELECT * FROM t WHERE x IL").contains(&"ILIKE".to_owned()));
    // ILIKE is not offered for SQL Server.
    let mssql = call("sqlserver");
    let items = SqlAnalyser.complete(&mssql.request("IL"), 2).unwrap();
    assert!(items.iter().all(|i| i.insert != "ILIKE"));
    for text in [
        "SELECT 'sel",
        "-- sel",
        "SELECT \"sel",
        "SELECT t.sel",
        "SELECT @sel",
        "/* sel",
    ] {
        assert!(complete(text).is_empty(), "{text}");
    }
    // After a closed string or comment, words are offered again.
    assert!(!complete("SELECT 'a' AS x FR").is_empty());
    assert!(!complete("/* c */ SEL").is_empty());
}

#[test]
fn formatting_changes_only_whitespace() {
    let text = "select a, b from t where x = $1 and y = 'it''s';\n-- next\ninsert into t (a) values (1);\n";
    let out = format("postgresql", text).unwrap();
    assert_ne!(out, text);
    let tokens = |s: &str| {
        let l = lex(s, Dialect::PostgreSql, LexLimits::DEFAULT, || true).unwrap();
        l.tokens
            .iter()
            .map(|t| (t.kind, s[t.range.clone()].to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(tokens(text), tokens(&out));
    assert!(out.contains("'it''s'") && out.contains("$1") && out.contains("-- next"));
    // Formatting is stable.
    assert_eq!(format("postgresql", &out).unwrap(), out);
}

#[test]
fn formatting_keeps_go_batches_and_brackets() {
    let text = "select top 10 [Order Id], @p from dbo.[t] where n = N'x'\nGO\nselect 2\nGO 3\n";
    let out = format("sqlserver", text).unwrap();
    assert!(out.contains("\nGO\n") && out.contains("\nGO 3"), "{out}");
    assert!(out.contains("[Order Id]") && out.contains("N'x'") && out.contains("@p"));
}

#[test]
fn formatting_is_refused_when_it_cannot_be_checked() {
    let refused = |dialect: &str, text: &str| match format(dialect, text) {
        Err(why) => why,
        other => panic!("{text}: {other:?}"),
    };
    // A lexical error.
    assert!(refused("generic", "select 'open").contains("fix the error"));
    // sqlformat would split the E'' prefix from its string.
    refused("postgresql", r"select e'a\'b' from t");
    // sqlformat would reformat the body of a dollar-quoted function.
    refused(
        "postgresql",
        "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1 $$ LANGUAGE sql;",
    );
    // Adjacent literals rely on their line break.
    assert!(refused("postgresql", "select 'a'\n'b'").contains("adjacent"));
    // Deep nesting: sqlformat's output would grow with the square of it.
    let deep = format!("select {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(refused("generic", &deep).contains("nesting deeper"));
    let cases = format!(
        "select {}1{}",
        "case when a then ".repeat(2_000),
        " end".repeat(2_000)
    );
    assert!(refused("generic", &cases).contains("nesting deeper"));
    // Within the cap it formats.
    let some = format!(
        "select {}1{}",
        "case when a then ".repeat(3),
        " end".repeat(3)
    );
    assert!(format("generic", &some).is_ok());
    // MySQL client delimiters.
    assert!(refused("mysql", "DELIMITER $$\nselect 1$$\nDELIMITER ;\n").contains("DELIMITER"));
}

#[test]
fn a_statement_that_cannot_be_checked_is_left_and_the_others_formatted() {
    // sqlformat would split `@@ROWCOUNT` and `0x1F` (seen on SQL Server
    // 2022 samples): that statement stays as written.
    let text = "select @@ROWCOUNT, 0x1F;\n-- between\nselect a, b from t;";
    let out = format("sqlserver", text).unwrap();
    assert!(
        out.starts_with("select @@ROWCOUNT, 0x1F;\n-- between\n"),
        "{out}"
    );
    assert!(
        out.ends_with("select\n    a,\n    b\nfrom\n    t;"),
        "{out}"
    );
}

#[test]
fn more_edits_than_the_host_takes_become_one() {
    let text = "select   1;\n".repeat(30);
    let mut c = call("generic");
    c.limits.max_edits = 10;
    let options = FormatOptions {
        tab_size: 2,
        insert_spaces: true,
    };
    let edits = edits_of(
        SqlAnalyser
            .format(&c.request(&text), None, options)
            .unwrap(),
    );
    assert_eq!(edits.len(), 1);
    assert_eq!(apply(&text, &edits), "select\n  1;\n".repeat(30));
}

#[test]
fn range_formatting_touches_only_the_statements_in_range() {
    let text = "select   1;\nselect a,b from t;\nselect   3;";
    let c = call("generic");
    let start = text.find("select a").unwrap();
    let edits = edits_of(
        SqlAnalyser
            .format(
                &c.request(text),
                Some(start..start + 3),
                FormatOptions {
                    tab_size: 2,
                    insert_spaces: true,
                },
            )
            .unwrap(),
    );
    let out = apply(text, &edits);
    assert!(
        out.starts_with("select   1;\n") && out.ends_with("\nselect   3;"),
        "{out}"
    );
    assert_ne!(out, text);
}

#[test]
fn already_formatted_text_is_unchanged() {
    let c = call("generic");
    let options = FormatOptions {
        tab_size: 2,
        insert_spaces: true,
    };
    let outcome = SqlAnalyser.format(&c.request("SELECT\n  1;"), None, options);
    assert_eq!(outcome, Ok(FormatOutcome::Unchanged));
}

#[test]
fn outcomes_distinguish_complete_partial_and_refused() {
    assert!(matches!(
        outcome("generic", "select   1;"),
        FormatOutcome::Complete { .. }
    ));
    // One statement sqlformat would corrupt, one it can format: partial,
    // with the skipped statement's range and reason.
    let text = "select @@ROWCOUNT, 0x1F;\nselect a, b from t;";
    let FormatOutcome::Partial { edits, skipped } = outcome("sqlserver", text) else {
        panic!("not partial");
    };
    assert_eq!(skipped.total, 1);
    let region = &skipped.regions[0];
    assert_eq!(&text[region.range.clone()], "select @@ROWCOUNT, 0x1F");
    assert!(
        region.reason.contains("more than whitespace"),
        "{}",
        region.reason
    );
    assert!(edits.iter().all(|e| e.range.start >= region.range.end));
    // Every statement skipped: refused, with the regions.
    let FormatOutcome::Refused { reason, skipped } =
        outcome("mysql", "select /*! 1 */ a;\nselect /*+ x */ b;")
    else {
        panic!("not refused");
    };
    assert!(reason.contains("executable"), "{reason}");
    assert_eq!(skipped.total, 2);
    // A whole-file refusal lists no regions.
    let FormatOutcome::Refused { skipped, .. } = outcome("generic", "select 'open") else {
        panic!("not refused");
    };
    assert!(skipped.is_empty());
}

#[test]
fn a_cancelled_format_stops() {
    let token = CancelToken::new();
    token.cancel();
    let c = Call {
        budget: AnalysisBudget::new(token, Instant::now() + Duration::from_secs(30)),
        ..call("generic")
    };
    let text = "select   1;\n".repeat(10_000);
    let options = FormatOptions {
        tab_size: 2,
        insert_spaces: true,
    };
    assert_eq!(
        SqlAnalyser.format(&c.request(&text), None, options),
        Err(AnalysisError::Cancelled)
    );
}

#[test]
fn pathological_input_is_bounded() {
    // Deep nesting: counted, not recursed.
    let deep = format!("SELECT {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(analyse("generic", &deep).diagnostics.is_empty());
    let unbalanced = format!("SELECT {}1{}", "(".repeat(100_000), ")".repeat(99_999));
    assert_eq!(codes("generic", &unbalanced), ["unclosed-paren"]);
    let comments = "/*".repeat(50_000);
    assert_eq!(codes("postgresql", &comments), ["unterminated-comment"]);
    // Many unclosed parentheses: errors capped.
    let many = "(".repeat(10_000);
    assert!(analyse("generic", &many).diagnostics.len() <= 200);
    // One very long line and many statements.
    let long = format!("SELECT '{}';", "x".repeat(2_000_000));
    assert!(analyse("generic", &long).diagnostics.is_empty());
    // Cut short at the token limit inside a statement: no false error.
    let cut = lex(
        "SELECT (1, 2, 3);",
        Dialect::Generic,
        LexLimits {
            max_tokens: 4,
            ..LexLimits::DEFAULT
        },
        || true,
    )
    .unwrap();
    assert!(cut.truncated && cut.errors.is_empty(), "{:?}", cut.errors);
    let statements = "SELECT 1;\n".repeat(50_000);
    let r = analyse("generic", &statements);
    assert_eq!(r.outline.len(), 50_000);
}

#[test]
fn a_cancelled_call_stops() {
    let c = call("generic");
    let token = CancelToken::new();
    token.cancel();
    let cancelled = Call {
        budget: AnalysisBudget::new(token, Instant::now() + Duration::from_secs(30)),
        ..c
    };
    let text = "SELECT 1;\n".repeat(10_000);
    assert_eq!(
        SqlAnalyser.analyse(&cancelled.request(&text)).unwrap_err(),
        AnalysisError::Cancelled
    );
}

#[test]
fn tokens_cover_dialect_specific_forms() {
    let kinds = |d: Dialect, s: &str| {
        lex(s, d, LexLimits::DEFAULT, || true)
            .unwrap()
            .tokens
            .iter()
            .map(|t| (t.kind, s[t.range.clone()].to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds(Dialect::PostgreSql, "$1 $tag$x$tag$ x::int"),
        [
            (Kind::Param, "$1".into()),
            (Kind::String, "$tag$x$tag$".into()),
            (Kind::Word, "x".into()),
            (Kind::Op, "::".into()),
            (Kind::Word, "int".into()),
        ]
    );
    assert_eq!(
        kinds(Dialect::MySql, "1--1 -- c"),
        [
            (Kind::Number, "1".into()),
            (Kind::Op, "--".into()),
            (Kind::Number, "1".into()),
            (Kind::LineComment, "-- c".into()),
        ]
    );
    assert_eq!(
        kinds(Dialect::SqlServer, "GO\n@a @@b [x]]y]"),
        [
            (Kind::Command, "GO".into()),
            (Kind::Param, "@a".into()),
            (Kind::Param, "@@b".into()),
            (Kind::QuotedIdent, "[x]]y]".into()),
        ]
    );
}

/// `verify` on an original and a hand-written "formatted" text.
fn verified(dialect: Dialect, original: &str, formatted: &str) -> bool {
    let lexed = lex(original, dialect, LexLimits::DEFAULT, || true).unwrap();
    let tokens: Vec<_> = lexed.tokens.iter().collect();
    super::format::verify(original, &tokens, formatted, dialect, LexLimits::DEFAULT).is_ok()
}

#[test]
fn whitespace_sensitive_syntax_is_kept_or_refused() {
    // Blanks and line breaks between ordinary tokens may change.
    assert!(verified(
        Dialect::Generic,
        "select a,b from t",
        "select\n  a,\n  b\nfrom\n  t"
    ));
    // Two operator tokens that touch must keep touching, and the reverse.
    assert!(!verified(
        Dialect::SqlServer,
        "select * from db..t",
        "select * from db. .t"
    ));
    assert!(!verified(
        Dialect::Generic,
        "select a . . b",
        "select a .. b"
    ));
    // A charset introducer touches its string.
    assert!(!verified(
        Dialect::MySql,
        "select _utf8mb4'x'",
        "select _utf8mb4 'x'"
    ));
    // A word that would start a line and become a batch separator.
    assert!(!verified(
        Dialect::SqlServer,
        "select a, go from t",
        "select a,\ngo\nfrom t"
    ));
    // A line comment that would swallow what follows it.
    assert!(!verified(
        Dialect::Generic,
        "select 1 -- c\n, 2",
        "select 1 -- c , 2"
    ));
    // Block comments must stay exactly as written.
    assert!(!verified(
        Dialect::Generic,
        "select /* a\n  b */ 1",
        "select /* a\n b */ 1"
    ));
}

#[test]
fn dialect_tokens_that_must_not_be_split_are_one_token() {
    let one = |d: Dialect, s: &str| {
        let l = lex(s, d, LexLimits::DEFAULT, || true).unwrap();
        l.tokens
            .iter()
            .map(|t| (t.kind, s[t.range.clone()].to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        one(Dialect::PostgreSql, "a @> b #>> c ?| d"),
        [
            (Kind::Word, "a".into()),
            (Kind::Op, "@>".into()),
            (Kind::Word, "b".into()),
            (Kind::Op, "#>>".into()),
            (Kind::Word, "c".into()),
            (Kind::Op, "?|".into()),
            (Kind::Word, "d".into()),
        ]
    );
    assert_eq!(
        one(Dialect::PostgreSql, "x = :'name'")[2],
        (Kind::Param, ":'name'".into())
    );
    assert_eq!(
        one(Dialect::SqlServer, "select $(Db), #t, ##g"),
        [
            (Kind::Word, "select".into()),
            (Kind::Param, "$(Db)".into()),
            (Kind::Op, ",".into()),
            (Kind::Word, "#t".into()),
            (Kind::Op, ",".into()),
            (Kind::Word, "##g".into()),
        ]
    );
}

#[test]
fn client_commands_are_lines_of_their_own_and_left_alone() {
    let cases = [
        (
            "sqlserver",
            ":setvar Db test\nselect   1\nGO\n!!dir\nselect   2",
            ":setvar Db test",
        ),
        (
            "sqlite",
            ".headers on\nselect   1;\n.tables\nselect   2;",
            ".tables",
        ),
        (
            "postgresql",
            "\\set x 1\nselect   1;\n\\i other.sql\nselect   2;",
            "\\i other.sql",
        ),
    ];
    for (dialect, text, command) in cases {
        let r = analyse(dialect, text);
        assert!(r.diagnostics.is_empty(), "{dialect}: {:?}", r.diagnostics);
        assert_eq!(names(&r), ["SELECT", "SELECT"], "{dialect}");
        let out = format(dialect, text).unwrap();
        assert!(
            out.contains(command) && out.contains("select\n    1"),
            "{dialect}: {out}"
        );
        assert_eq!(out.lines().next(), text.lines().next());
    }
}

#[test]
fn executable_comments_and_hints_are_not_formatted() {
    let refused = |dialect: &str, text: &str| match format(dialect, text) {
        Err(why) => assert!(why.contains("executable"), "{why}"),
        other => panic!("{text}: {other:?}"),
    };
    refused("mysql", "select /*! STRAIGHT_JOIN */ a from t");
    refused("mysql", "select /*M! 1, */ a from t");
    refused("mysql", "select /*+ INDEX(t i) */ a from t");
    refused("generic", "select a --+ hint\nfrom t");
    // An ordinary comment is fine.
    assert!(format("mysql", "select /* note */ a from t").is_ok());
}

#[test]
fn a_cut_short_lex_is_never_formatted() {
    let c = call("generic");
    let text = "select   1;\nselect   2;";
    let options = FormatOptions {
        tab_size: 2,
        insert_spaces: true,
    };
    let limits = LexLimits {
        max_tokens: 3,
        ..LexLimits::DEFAULT
    };
    match super::format::format_with(&c.request(text), None, options, limits) {
        Ok(FormatOutcome::Refused { reason, .. }) => {
            assert!(reason.contains("too large"), "{reason}")
        }
        other => panic!("{other:?}"),
    }
}
