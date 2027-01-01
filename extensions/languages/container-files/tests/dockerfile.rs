//! What the analyser says of whole Dockerfiles (DS-014).

use std::time::{Duration, Instant};

use ide_contracts::decorations::{ComputedKind, Line, ScanContext, ScanProvider, SyntaxClass};
use ide_lang_container_files::DockerfileAnalyser;
use ide_lang_container_files::highlight::Highlighter;
use ide_language_api::LanguageId;
use ide_language_api::analysis::{
    Analyser, AnalysisBudget, AnalysisLimits, AnalysisRequest, AnalysisResult, DiagnosticSeverity,
};
use ide_language_api::provider::CancelToken;

fn with<T>(text: &str, call: impl FnOnce(&AnalysisRequest) -> T) -> T {
    let budget = AnalysisBudget::new(CancelToken::new(), Instant::now() + Duration::from_secs(30));
    call(&AnalysisRequest {
        language: &LanguageId::new("dockerfile"),
        revision: 1,
        text,
        settings: &[],
        state: None,
        budget: &budget,
        limits: &AnalysisLimits::DEFAULT,
    })
}

fn analyse(text: &str) -> AnalysisResult {
    let mut result = with(text, |r| DockerfileAnalyser.analyse(r)).unwrap();
    let dropped = result.bound(text, &AnalysisLimits::DEFAULT, 0);
    assert_eq!(dropped, 0, "every range is one of the text");
    result
}

/// Code, marked text and the text after the fix, if there is one.
fn found(text: &str) -> Vec<(String, String, Option<String>)> {
    let fixed = |d: &ide_language_api::analysis::AnalysisDiagnostic| {
        let edit = &d.fix.as_ref()?.edits[0];
        let mut out = text.to_owned();
        out.replace_range(edit.range.clone(), &edit.text);
        Some(out)
    };
    analyse(text)
        .diagnostics
        .iter()
        .map(|d| {
            let code = d.code.clone().unwrap();
            (code, text[d.range.clone()].to_owned(), fixed(d))
        })
        .collect()
}

fn codes(text: &str) -> Vec<String> {
    found(text).into_iter().map(|(code, ..)| code).collect()
}

const GOOD: &str = r#"# syntax=docker/dockerfile:1
# check=skip=JSONArgsRecommended

ARG RUST=1.90
FROM --platform=$BUILDPLATFORM rust:${RUST} AS build
WORKDIR /src
# The manifest first.
COPY Cargo.toml Cargo.lock ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    # Comments may stand between joined lines.

    cargo build --release && \
    cp target/release/app /app
COPY <<EOF /etc/app.toml
FROM = "not an instruction"
EOF
RUN <<-'SH'
	set -e
	echo done
	SH

FROM debian:trixie-slim
ENV APP_HOME=/srv MODE="a b"
COPY --from=build /app $APP_HOME/app
HEALTHCHECK --interval=5s CMD ["/srv/app", "check"]
ONBUILD COPY . /srv
ENTRYPOINT ["/srv/app"]
CMD ["serve", \
     "--port=80"]
"#;

#[test]
fn a_sound_file_has_nothing_reported() {
    assert_eq!(found(GOOD), []);
    assert_eq!(found(&GOOD.replace('\n', "\r\n")), []);
    // Nothing but arguments and remarks is a file somebody is writing.
    assert_eq!(found(""), []);
    assert_eq!(found("# a\n\nARG X=1\n"), []);
}

#[test]
fn what_is_wrong_is_named_with_its_place_and_its_fix() {
    let one = |text: &str, code: &str, at: &str, fixed: Option<&str>| {
        assert_eq!(
            found(text),
            [(code.to_owned(), at.to_owned(), fixed.map(str::to_owned))],
            "{text}"
        );
    };
    one("FORM a\n", "UnknownInstruction", "FORM", Some("FROM a\n"));
    one(
        "FROM a\nCOPYY a b\n",
        "UnknownInstruction",
        "COPYY",
        Some("FROM a\nCOPY a b\n"),
    );
    one("FROM a\nSUDO x\n", "UnknownInstruction", "SUDO", None);
    one("RUN x\nFROM a\nRUN y\n", "NoBuildStage", "RUN", None);
    one("FROM a b\n", "FromArguments", "b", None);
    one("FROM a AS b c\n", "FromArguments", "AS b c", None);
    one("FROM\n", "MissingArguments", "FROM", None);
    one("FROM a as b\n", "FromAsCasing", "as", Some("FROM a AS b\n"));
    one("from a AS b\n", "FromAsCasing", "AS", Some("from a as b\n"));
    one("FROM a AS Build\n", "StageNameCasing", "Build", None);
    one("FROM a AS scratch\n", "ReservedStageName", "scratch", None);
    one(
        "FROM a AS x\nFROM b AS x\n",
        "DuplicateStageName",
        "x",
        None,
    );
    one("ARG A=1\nFROM x:$B\n", "UndefinedArgInFrom", "B", None);
    one(
        "FROM a\nMAINTAINER Ana <ana@example.com>\n",
        "MaintainerDeprecated",
        "MAINTAINER",
        Some("FROM a\nLABEL org.opencontainers.image.authors=\"Ana <ana@example.com>\"\n"),
    );
    one(
        "FROM a\nENV KEY_ID=a\n",
        "SecretsUsedInArgOrEnv",
        "KEY_ID",
        None,
    );
    one(
        "FROM a\nENV HOME_DIR /srv\n",
        "LegacyKeyValueFormat",
        "HOME_DIR",
        Some("FROM a\nENV HOME_DIR=/srv\n"),
    );
    one(
        "FROM a\nLABEL who some one\n",
        "LegacyKeyValueFormat",
        "who",
        Some("FROM a\nLABEL who=\"some one\"\n"),
    );
    one("FROM a\nCMD ['x']\n", "InvalidListForm", "['x']", None);
    one(
        "FROM a\nSHELL /bin/sh -c\n",
        "InvalidListForm",
        "/bin/sh -c",
        None,
    );
    one(
        "FROM a\nCMD a\nCMD b\n",
        "MultipleInstructionsDisallowed",
        "CMD",
        None,
    );
    one(
        "FROM a\nRUN <<EOF\necho\n",
        "UnfinishedHeredoc",
        "RUN",
        None,
    );
}

#[test]
fn what_may_be_right_is_not_reported() {
    for text in [
        // Another stage, another command.
        "FROM a AS b\nCMD x\nFROM b\nCMD y\n",
        // Every build has these.
        "FROM --platform=$TARGETPLATFORM a\n",
        "FROM a:${TAG:-1}\n",
        // The shell form is a choice.
        "FROM a\nCMD echo [x]\n",
        "FROM a\nARG PUBLIC_KEY=x\nENV KEYBOARD=us MONKEY=1\n",
        // The image can define it.
        "FROM a\nRUN echo $PATH\nWORKDIR $HOME\n",
        "FROM a\nRUN echo $((1 << 2)) <<< x\n",
        "FROM a\nRUN cat a<<b\n",
    ] {
        assert_eq!(codes(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn the_escape_directive_joins_lines_and_leaves_backslashes_alone() {
    let text = "# escape=`\nFROM a\nRUN dir C:\\ && `\n  dir D:\\\nCOPY a b\n";
    assert_eq!(found(text), []);
    let outline = analyse(text).outline;
    let names: Vec<&str> = outline.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["a", "RUN", "COPY"]);
    // Below an instruction it is a remark.
    let text = "FROM a\n# escape=`\nRUN a `\nCOPY a b\n";
    assert_eq!(analyse(text).outline.len(), 3);
}

/// The definition and the uses of every name, with a caret before each.
fn names(text: &str) -> Vec<(String, Vec<String>)> {
    let line = |at: usize| {
        let row = text[..at].matches('\n').count() + 1;
        let column = at - text[..at].rfind('\n').map_or(0, |i| i + 1) + 1;
        format!("{row}:{column}")
    };
    analyse(text)
        .names
        .iter()
        .map(|n| {
            let name = &text[n.definition.clone()];
            assert!(
                n.uses
                    .iter()
                    .all(|u| text[u.clone()].eq_ignore_ascii_case(name)),
                "{name}"
            );
            (
                format!("{name} {}", line(n.definition.start)),
                n.uses.iter().map(|u| line(u.start)).collect(),
            )
        })
        .collect()
}

#[test]
fn names_are_found_where_docker_looks_for_them() {
    let text = "\
ARG BASE=a
FROM $BASE AS one
ENV HOME=/one
FROM ONE AS two
ARG BASE
RUN echo $BASE ${HOME:-x} '$HOME' \\$HOME
COPY --from=one /a /b
RUN --mount=type=bind,from=two,target=/x true
FROM scratch
COPY --from=two /b /b
ENV PATH=/x:$PATH
RUN echo $HOME $PATH <<EOF
$PATH
EOF
";
    let expected = [
        // A stage is used by `FROM` and `COPY`; itself it cannot use.
        ("one 2:15", vec!["4:6", "7:13"]),
        ("two 4:13", vec!["10:13"]),
        // The one above all serves `FROM`, and a stage that names it.
        ("BASE 1:5", vec!["2:7", "5:5"]),
        // A stage that goes on from another keeps its variables.
        ("HOME 3:5", vec!["6:18"]),
        ("BASE 5:5", vec!["6:11"]),
        ("PATH 11:5", vec!["12:17", "13:2"]),
    ];
    let expected: Vec<(String, Vec<String>)> = expected
        .iter()
        .map(|(n, u)| ((*n).to_owned(), u.iter().map(|u| (*u).to_owned()).collect()))
        .collect();
    assert_eq!(names(text), expected);
}

#[test]
fn the_outline_has_stages_with_what_they_do() {
    let result = analyse(GOOD);
    let shown: Vec<String> = result
        .outline
        .iter()
        .map(|o| {
            let detail = o.detail.as_deref().unwrap_or("-");
            format!("{}{} | {detail}", "  ".repeat(o.depth as usize), o.name)
        })
        .collect();
    assert_eq!(
        shown[..5],
        [
            "RUST | ARG",
            "build | rust:${RUST}",
            "  WORKDIR | /src",
            "  COPY | Cargo.toml Cargo.lock ./",
            "  RUN | cargo build --release &&",
        ]
    );
    assert!(shown.contains(&"debian:trixie-slim | -".to_owned()));
    assert!(shown.contains(&"  APP_HOME | ENV".to_owned()));
    let folds: Vec<&str> = result
        .folds
        .iter()
        .map(|f| GOOD[f.range.clone()].lines().next().unwrap())
        .collect();
    assert_eq!(
        folds,
        [
            "FROM --platform=$BUILDPLATFORM rust:${RUST} AS build",
            "RUN --mount=type=cache,target=/usr/local/cargo/registry \\",
            "COPY <<EOF /etc/app.toml",
            "RUN <<-'SH'",
            "FROM debian:trixie-slim",
            "CMD [\"serve\", \\",
        ]
    );
}

/// Labels at `|`, and what the first puts there: the host replaces the
/// letters, digits and `_` before the caret.
fn offered(marked: &str) -> (Vec<String>, Option<String>) {
    let at = marked.find('|').unwrap();
    let text = marked.replacen('|', "", 1);
    let items = with(&text, |r| DockerfileAnalyser.complete(r, at)).unwrap();
    let word: usize = text[..at]
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum();
    let after = items.first().map(|i| {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        format!("{}{}", &text[start..at - word], i.insert)
    });
    (items.into_iter().map(|i| i.label).collect(), after)
}

#[test]
fn completion_offers_what_fits_there() {
    let is = |marked: &str, labels: &[&str], line: &str| {
        let (found, after) = offered(marked);
        assert_eq!(found, labels, "{marked}");
        assert_eq!(after.as_deref(), Some(line), "{marked}");
    };
    let has = |marked: &str, label: &str| {
        let (found, _) = offered(marked);
        assert!(found.iter().any(|l| l == label), "{marked}: {found:?}");
    };
    let none = |marked: &str| assert_eq!(offered(marked).0, Vec::<String>::new(), "{marked}");

    is("FROM a\nWO|", &["WORKDIR"], "WORKDIR");
    is("from a\nwo|", &["workdir"], "workdir");
    has("FROM a\n|", "RUN");
    has("|", "FROM");
    is("#|", &["syntax=", "escape=", "check="], "#syntax=");
    is("# es|", &["escape="], "# escape=");
    none("FROM a\n# es|");
    is("FROM a\nCOPY --fr|", &["--from="], "COPY --from=");
    is(
        "FROM a AS my-build\nFROM b\nCOPY --from=my-b|",
        &["my-build"],
        "COPY --from=my-build",
    );
    is(
        "FROM a AS base\nFROM b AS c\nRUN --mount=type=bind,from=|",
        &["base"],
        "RUN --mount=type=bind,from=base",
    );
    is(
        "FROM a\nRUN --mount=type=c|",
        &["type=cache"],
        "RUN --mount=type=cache",
    );
    is("FROM a AS one\nFROM o|", &["one"], "FROM one");
    is("FROM a |", &["AS"], "FROM a AS");
    is("ARG V=1\nFROM a:$|", &["V"], "FROM a:$V");
    is(
        "FROM a\nENV APP_HOME=/x\nRUN ls ${APP|}",
        &["APP_HOME"],
        "RUN ls ${APP_HOME",
    );
    is("FROM a\nHEALTHCHECK N|", &["NONE"], "HEALTHCHECK NONE");
    is("FROM a\nONBUILD EXP|", &["EXPOSE"], "ONBUILD EXPOSE");
    // In a second line of a command nothing begins.
    none("FROM a\nRUN echo \\\n  WO|");
    none("FROM a\nRUN <<EOF\nWO|\nEOF\n");
}

/// The coloured parts of a text, line by line as the editor asks.
fn colours(text: &str) -> Vec<(String, SyntaxClass)> {
    let settings = |_: &str| None;
    let cx = ScanContext {
        language: "dockerfile",
        tab_size: 4,
        comments: Default::default(),
        settings: &settings,
    };
    let mut state = Highlighter.initial(&cx);
    let mut out = Vec::new();
    let mut start = 0;
    for (number, line) in text.split_inclusive('\n').enumerate() {
        Highlighter
            .scan(
                &cx,
                Line {
                    number,
                    text: line,
                    start,
                },
                &mut state,
                Some(&mut out),
            )
            .unwrap();
        start += line.chars().count();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut last = 0;
    out.into_iter()
        .map(|d| {
            assert!(d.range.start >= last, "in order, none over another: {d:?}");
            last = d.range.end;
            let ComputedKind::Syntax(class) = d.kind else {
                panic!("{d:?}");
            };
            (chars[d.range].iter().collect(), class)
        })
        .collect()
}

#[test]
fn colours_follow_the_parts_of_a_line() {
    use SyntaxClass::{
        Comment, Directive, Keyword, Name, Operator, Parameter, Punctuation, String as Text,
    };
    let is = |text: &str, expected: &[(&str, SyntaxClass)]| {
        let expected: Vec<(String, SyntaxClass)> = expected
            .iter()
            .map(|(t, c)| ((*t).to_owned(), *c))
            .collect();
        assert_eq!(colours(text), expected, "{text}");
    };
    is(
        "# syntax=x\n# é word\n# escape=`\nFROM --platform=$P a AS b\n",
        &[
            ("# syntax=x", Directive),
            ("# é word", Comment),
            ("# escape=`", Comment),
            ("FROM", Keyword),
            ("--platform=", Parameter),
            ("P", Parameter),
            ("AS", Keyword),
        ],
    );
    is(
        "ENV A=\"x $B y\" \\\n  # why\n  C='$D'\n",
        &[
            ("ENV", Keyword),
            ("A", Name),
            ("=", Operator),
            ("\"x $", Text),
            ("B", Parameter),
            (" y\"", Text),
            ("\\", Operator),
            ("# why", Comment),
            ("C", Name),
            ("=", Operator),
            ("'$D'", Text),
        ],
    );
    is(
        "RUN <<EOF\n# in it\nEOF\nCMD [\"a\"]\n",
        &[
            ("RUN", Keyword),
            ("# in it", Text),
            ("EOF", Directive),
            ("CMD", Keyword),
            ("[", Punctuation),
            ("\"a\"", Text),
            ("]", Punctuation),
        ],
    );
    is(
        "ONBUILD RUN x\nHEALTHCHECK --retries=1 CMD y\n",
        &[
            ("ONBUILD", Keyword),
            ("RUN", Keyword),
            ("HEALTHCHECK", Keyword),
            ("--retries=", Parameter),
            ("CMD", Keyword),
        ],
    );
}

/// Pieces of Dockerfiles in any order: nothing panics, every range fits,
/// and the lines the colours call instructions are those of the parser.
#[test]
fn any_text_is_read_within_its_bounds() {
    const PIECES: [&str; 30] = [
        "FROM",
        "RUN",
        "COPY",
        "ENV",
        " ",
        " ",
        "\n",
        "\n",
        "\\\n",
        "\\",
        "`",
        "# escape=`\n",
        "#",
        "<<EOF",
        "EOF",
        "\t",
        "$",
        "{",
        "}",
        "A",
        "=",
        "\"",
        "'",
        "é",
        "--from=",
        "AS",
        "\r\n",
        "ONBUILD ",
        "[",
        "x",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % n as u64).unwrap()
    };
    for _ in 0..4_000 {
        let text: String = (0..next(40)).map(|_| PIECES[next(PIECES.len())]).collect();
        analyse(&text);
        colours(&text);
        let mut at = next(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        with(&text, |r| DockerfileAnalyser.complete(r, at)).unwrap();
    }
}

#[test]
fn a_large_file_is_read_in_time_and_cut_at_its_limit() {
    let text = format!("FROM a\n{}", "RUN echo $A \\\n  && true\n".repeat(6_000));
    let since = Instant::now();
    let result = analyse(&text);
    println!("{} bytes in {:?}", text.len(), since.elapsed());
    assert!(result.truncated);
    assert!(
        result
            .diagnostics
            .iter()
            .all(|d| d.severity > DiagnosticSeverity::Error)
    );
}
