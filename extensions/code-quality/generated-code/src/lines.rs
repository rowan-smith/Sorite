//! Lines that say where the next ones came from: `#line` of C, C++ and C#,
//! and the line markers of a preprocessor.

/// Lines of a generated text that came from one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first and last line in the generated text, from 1.
    pub first: u32,
    pub last: u32,
    /// Which of [`Lines::files`].
    pub file: u32,
    /// The line there that `first` came from, from 1.
    pub line: u32,
    /// The last line there, when the generator gave a range. Without one
    /// each line of the text has its own.
    pub to: Option<u32>,
    /// From a header of the system (a preprocessor's flag 3).
    pub system: bool,
}

/// The origins that a text records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    pub files: Vec<String>,
    pub spans: Vec<Span>,
    /// More than this crate keeps.
    pub cut: bool,
}

/// The most spans that are kept.
const MAX_SPANS: usize = 200_000;

enum Mark<'a> {
    /// Back to the text itself, or to nothing.
    Own,
    At {
        line: u32,
        to: Option<u32>,
        file: Option<&'a str>,
        system: bool,
    },
}

impl Lines {
    /// Read `text`. Lines that lead back to `own`, the name of the text
    /// itself, have no origin: bison writes those around its own code.
    pub fn read(text: &str, own: &str) -> Self {
        let mut out = Self::default();
        let mut open: Option<Span> = None;
        let mut total = 0;
        for (i, line) in text.lines().enumerate() {
            let number = i as u32 + 1;
            total = number;
            let Some(mark) = mark(line) else { continue };
            let current = open.take();
            let file = current.map(|s| s.file);
            out.close(current, number - 1);
            let Mark::At {
                line,
                to,
                file: name,
                system,
            } = mark
            else {
                continue;
            };
            let file = match name {
                Some(name) if base(name) == base(own) => continue,
                Some(name) => out.file(name),
                // `#line 12` alone stays in the file before it.
                None => match file {
                    Some(file) => file,
                    None => continue,
                },
            };
            // Line 0 and `<built-in>` are what the compiler adds.
            if line == 0 || out.files[file as usize].starts_with('<') {
                continue;
            }
            open = Some(Span {
                first: number + 1,
                last: number + 1,
                file,
                line,
                to,
                system,
            });
        }
        out.close(open, total);
        out
    }

    fn file(&mut self, name: &str) -> u32 {
        let found = self.files.iter().position(|f| f == name);
        found.unwrap_or_else(|| {
            self.files.push(name.to_owned());
            self.files.len() - 1
        }) as u32
    }

    fn close(&mut self, span: Option<Span>, last: u32) {
        let Some(mut span) = span.filter(|s| s.first <= last) else {
            return;
        };
        if self.spans.len() >= MAX_SPANS {
            self.cut = true;
            return;
        }
        span.last = last;
        self.spans.push(span);
    }

    /// Where a line came from: the file and the line there.
    pub fn origin(&self, line: u32) -> Option<(u32, u32)> {
        let i = self.spans.partition_point(|s| s.last < line);
        let span = self.spans.get(i).filter(|s| s.first <= line)?;
        let there = span.line.saturating_add(line - span.first);
        Some((span.file, span.to.map_or(there, |to| there.min(to))))
    }

    /// The lines that came from a line of a file, at most `limit`.
    pub fn made_from(&self, file: u32, line: u32, limit: usize) -> Vec<u32> {
        let mut out = Vec::new();
        for span in self.spans.iter().filter(|s| s.file == file) {
            let length = span.last - span.first;
            let end = span.to.unwrap_or(span.line.saturating_add(length));
            if line >= span.line && line <= end {
                out.push(span.first + (line - span.line).min(length));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }
}

fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn mark(line: &str) -> Option<Mark<'_>> {
    let rest = line.trim_start().strip_prefix('#')?;
    let rest = rest.trim_start_matches([' ', '\t']);
    let (rest, marker) = match rest.strip_prefix("line") {
        Some(rest) => (rest.trim_start(), false),
        // `# 12 "file" 1 3`
        None if rest.starts_with(|c: char| c.is_ascii_digit()) => (rest, true),
        None => return None,
    };
    if rest.starts_with("default") || rest.starts_with("hidden") {
        return Some(Mark::Own);
    }
    let (place, tail) = match rest.find('"') {
        Some(at) => (&rest[..at], Some(&rest[at + 1..])),
        None => (rest, None),
    };
    let (file, flags) = match tail {
        Some(tail) => {
            let end = tail.rfind('"')?;
            (Some(&tail[..end]), &tail[end + 1..])
        }
        None => (None, ""),
    };
    let place = place.trim();
    let (line, to) = if let Some(range) = place.strip_prefix('(') {
        // C#: `(3,6)-(3,11) 6`
        let (from, rest) = range.split_once(',')?;
        let to = rest.split_once('(')?.1.split(',').next()?;
        (from.trim().parse().ok()?, Some(to.trim().parse().ok()?))
    } else {
        (place.split_whitespace().next()?.parse().ok()?, None)
    };
    let to = to.filter(|to| *to >= line);
    let system = marker && flags.split_whitespace().any(|f| f == "3");
    Some(Mark::At {
        line,
        to,
        file,
        system,
    })
}

/// For a line marker, whether it leads into a header of the system.
pub(crate) fn marks_system(line: &str) -> Option<bool> {
    match mark(line)? {
        Mark::Own => None,
        Mark::At { system, .. } => Some(system),
    }
}
