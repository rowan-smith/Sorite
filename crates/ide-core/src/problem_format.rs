//! Problems in the output of a command nobody wrote a parser for (DS-015).
//! The person says in the configuration how its tool writes them; nothing
//! is guessed from the program's name.

use std::path::PathBuf;
use std::sync::LazyLock;

use ide_languages::provider::{
    OutputParser, OutputStream, ParsedItem, RawOutput, TaskDiagnostic, TaskSeverity,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Longest line looked at.
const MAX_LINE: usize = 4096;

/// How a command writes the problems it finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProblemFormat {
    /// `file:line:column: error: message`, as GCC, Clang, Go and most
    /// linters write it. The column or the severity may be missing.
    Colons,
    /// `file(line,column): error CODE: message`, as MSBuild and the
    /// TypeScript compiler write it.
    Parentheses,
}

impl ProblemFormat {
    pub const ALL: [Self; 2] = [Self::Colons, Self::Parentheses];

    /// What such a line looks like.
    pub fn example(self) -> &'static str {
        match self {
            Self::Colons => "file:line:column: error: message",
            Self::Parentheses => "file(line,column): error CODE: message",
        }
    }
}

/// What reads the output of a command that has no parser of its own.
/// `folders` are the ones the command writes, and where they are here.
pub(crate) fn parser(
    format: Option<ProblemFormat>,
    folders: &[(String, PathBuf)],
) -> Box<dyn OutputParser> {
    match format {
        None => Box::new(RawOutput),
        Some(format) => Box::new(Problems {
            format,
            folders: folders.to_vec(),
        }),
    }
}

#[derive(Debug)]
struct Problems {
    format: ProblemFormat,
    folders: Vec<(String, PathBuf)>,
}

static COLONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*((?:[A-Za-z]:)?[^:\s][^:]*):(\d{1,7}):(?:(\d{1,7}):)?\s*(?:(fatal error|error|warning|note|info|hint)\b(?:\[([^\]\s]{1,64})\])?:?\s*)?(\S.*)$")
        .expect("a valid expression")
});
static PARENTHESES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:\d+>)?([^\s(][^(]*)\((\d{1,7})(?:,(\d{1,7}))?(?:,\d+,\d+)?\)\s*:\s*(fatal error|error|warning|note|info|hint)\s*([A-Za-z]+\d+)?\s*:\s*(\S.*)$")
        .expect("a valid expression")
});

/// `line` without the colours a program gives it.
fn plain(line: &str) -> std::borrow::Cow<'_, str> {
    static COLOUR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]*[A-Za-z]").expect("a valid expression"));
    COLOUR.replace_all(line, "")
}

impl Problems {
    /// Where a path of the output is here. A path of one of the command's
    /// own folders is taken into the folder it is, and never out of it.
    fn here(&self, printed: &str) -> Option<PathBuf> {
        for (inside, here) in &self.folders {
            let rest = printed
                .strip_prefix(inside.trim_end_matches('/'))
                .and_then(|r| r.strip_prefix('/'));
            if let Some(rest) = rest
                && !rest.split('/').any(|part| part == "..")
            {
                // One name after the other: `/` is not how every system
                // writes a path.
                let mut path = here.clone();
                path.extend(rest.split('/').filter(|part| !part.is_empty()));
                return Some(path);
            }
        }
        let path = PathBuf::from(printed);
        // Somewhere else in the place it ran in: not the file of this
        // computer that has the same name.
        let same_name = |(_, here): &(String, PathBuf)| path.starts_with(here);
        let up = printed.split('/').any(|part| part == "..");
        (self.folders.is_empty() || !up && !self.folders.iter().any(same_name)).then_some(path)
    }
}

impl OutputParser for Problems {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if line.len() > MAX_LINE {
            return;
        }
        let line = plain(line);
        let (path, at, column, severity, code, message) = match self.format {
            ProblemFormat::Colons => {
                let Some(c) = COLONS.captures(&line) else {
                    return;
                };
                (c.get(1), c.get(2), c.get(3), c.get(4), c.get(5), c.get(6))
            }
            ProblemFormat::Parentheses => {
                let Some(c) = PARENTHESES.captures(&line) else {
                    return;
                };
                (c.get(1), c.get(2), c.get(3), c.get(4), c.get(5), c.get(6))
            }
        };
        let (Some(path), Some(at), Some(message)) = (path, at, message) else {
            return;
        };
        // A time or an address looks much the same.
        if self.format == ProblemFormat::Colons
            && (severity.is_none() && column.is_none() || !path.as_str().contains(['.', '/', '\\']))
        {
            return;
        }
        let Some(at) = at.as_str().parse().ok().filter(|l| *l > 0) else {
            return;
        };
        let Some(path) = self.here(path.as_str().trim()) else {
            return;
        };
        out.push(ParsedItem::Diagnostic(TaskDiagnostic {
            path,
            line: at,
            column: column.and_then(|c| c.as_str().parse().ok()),
            severity: match severity.map(|s| s.as_str()) {
                Some("warning") => TaskSeverity::Warning,
                Some("note" | "info" | "hint") => TaskSeverity::Note,
                _ => TaskSeverity::Error,
            },
            message: message.as_str().trim_end().to_owned(),
            source: None,
            code: code.map(|c| c.as_str().to_owned()),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(format: ProblemFormat, folders: &[(String, PathBuf)], line: &str) -> Vec<String> {
        let mut out = Vec::new();
        parser(Some(format), folders).line(OutputStream::Stderr, line, &mut out);
        out.into_iter()
            .map(|item| match item {
                ParsedItem::Diagnostic(d) => format!(
                    "{}|{}|{:?}|{:?}|{:?}|{}",
                    d.path.display(),
                    d.line,
                    d.column,
                    d.severity,
                    d.code,
                    d.message
                ),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn problems_are_read_in_the_format_the_person_chose() {
        use ProblemFormat::{Colons, Parentheses};
        for (format, line, want) in [
            (
                Colons,
                "src/a.c:3:7: error: expected `;`",
                "src/a.c|3|Some(7)|Error|None|expected `;`",
            ),
            (
                Colons,
                "./main.go:12:2: undefined: x",
                "./main.go|12|Some(2)|Error|None|undefined: x",
            ),
            (
                Colons,
                "\u{1b}[1mapp.py:4: \u{1b}[31mwarning[W1]: unused\u{1b}[0m",
                "app.py|4|None|Warning|Some(\"W1\")|unused",
            ),
            (
                Colons,
                "C:/w/a.c:3:7: note: here",
                "C:/w/a.c|3|Some(7)|Note|None|here",
            ),
            (
                Parentheses,
                "src/a.ts(3,7): error TS2304: Cannot find name 'x'.",
                "src/a.ts|3|Some(7)|Error|Some(\"TS2304\")|Cannot find name 'x'.",
            ),
        ] {
            assert_eq!(read(format, &[], line), [want], "{line}");
        }
    }

    #[test]
    fn a_line_of_another_kind_is_no_problem() {
        use ProblemFormat::{Colons, Parentheses};
        for line in [
            "",
            "Listening on http://localhost:8080",
            "12:30:01 started",
            "2026-12-27 12:30:01: started",
            "127.0.0.1:8080: ready",
            "error: something went wrong",
            "a.c:0:1: error: no such line",
        ] {
            assert!(read(Colons, &[], line).is_empty(), "{line}");
            assert!(read(Parentheses, &[], line).is_empty(), "{line}");
        }
        assert!(read(Parentheses, &[], "f(1): 3").is_empty());
    }

    /// The program saw its folder under another name.
    #[test]
    fn a_path_of_the_programs_own_folder_is_found_here() {
        let app = PathBuf::from("/home/me/app");
        let folders = [("/work".to_owned(), app.clone())];
        let read = |line| read(ProblemFormat::Colons, &folders, line);
        for (line, path) in [
            ("/work/src/a.c:1: error: x", app.join("src").join("a.c")),
            ("src/a.c:1: error: x", "src/a.c".into()),
            ("/working/a.c:1: error: x", "/working/a.c".into()),
        ] {
            let want = format!("{}|1|None|Error|None|x", path.display());
            assert_eq!(read(line), [want]);
        }
        // Never a file outside the folder, nor one that only has the name.
        for line in [
            "/home/me/app/a.c:1: error: x",
            "/work/../../etc/passwd:1: error: x",
            "../../etc/passwd:1: error: x",
        ] {
            assert!(read(line).is_empty(), "{line}");
        }
    }
}
