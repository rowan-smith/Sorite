//! The text that a panic of Rust leaves, with its stack when it was asked
//! for.

use super::{Cause, Crash, End, Frame, Kind, MAX_FRAMES, Thread};

/// Panics of one text.
const MAX_PANICS: usize = 256;
/// Lines of what a panic said, and characters of one.
const MAX_SAID: usize = 20;
const MAX_LINE: usize = 1_000;

/// `thread 'main' (4711) panicked at src/main.rs:4:45:`, or as Rust wrote it
/// before 1.73, with what it said in quotes before the place.
struct Head {
    name: String,
    id: Option<i64>,
    said: Option<String>,
    source: Option<(String, u32)>,
}

fn head(line: &str) -> Option<Head> {
    let at = line.find("thread '")?;
    let rest = &line[at + 8..];
    let (who, what) = rest.split_once(" panicked at ")?;
    let quote = who.rfind('\'')?;
    let id = who[quote + 1..].trim();
    let id = id.strip_prefix('(').and_then(|i| i.strip_suffix(')'));
    let (said, place) = match what.strip_prefix('\'').and_then(|w| w.rsplit_once("', ")) {
        Some((said, place)) => (Some(said.to_owned()), place),
        None => (None, what.trim_end().strip_suffix(':').unwrap_or(what)),
    };
    Some(Head {
        name: who[..quote].to_owned(),
        id: id.and_then(|i| i.parse().ok()),
        said,
        source: source(place),
    })
}

/// `src/main.rs:4:45` or `src/main.rs:4`.
fn source(place: &str) -> Option<(String, u32)> {
    let place = place.trim();
    let (path, last) = place.rsplit_once(':')?;
    let last: u32 = last.parse().ok()?;
    let with_column = (path.rsplit_once(':'))
        .and_then(|(path, line)| Some((path.to_owned(), line.parse::<u32>().ok()?)));
    let (path, line) = with_column.unwrap_or_else(|| (path.to_owned(), last));
    (!path.is_empty()).then_some((path, line))
}

/// `  12: shop::serve` or `  12:     0x55c7 - shop::serve`.
fn call(line: &str) -> Option<(u64, String)> {
    let (number, name) = line.trim_start().split_once(':')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let name = name.trim();
    let hex = name.strip_prefix("0x").and_then(|n| {
        let (address, name) = n.split_once(" - ")?;
        Some((u64::from_str_radix(address, 16).ok()?, name.trim()))
    });
    let (address, name) = hex.unwrap_or((0, name));
    (!name.is_empty()).then(|| (address, name.to_owned()))
}

/// The panics in a text, the first one first. Empty when it has none.
pub fn panics(text: &str) -> Option<Crash> {
    let mut threads: Vec<(Thread, String)> = Vec::new();
    let mut cut = false;
    let mut said: Option<Vec<&str>> = None;
    let mut stack = false;
    for line in text.lines().map(str::trim_end) {
        if let Some(head) = head(line) {
            finish(&mut threads, said.take());
            if threads.len() >= MAX_PANICS {
                cut = true;
                break;
            }
            said = head.said.is_none().then(Vec::new);
            stack = false;
            let frame = Frame {
                address: 0,
                module: None,
                place: None,
                function: None,
                source: head.source,
                inlined: false,
            };
            let thread = Thread {
                id: head.id,
                name: Some(head.name),
                frames: vec![frame],
                end: End::NoMemory,
            };
            threads.push((thread, head.said.unwrap_or_default()));
            continue;
        }
        let Some((thread, _)) = threads.last_mut() else {
            continue;
        };
        if line == "stack backtrace:" {
            finish(&mut threads, said.take());
            stack = true;
            if let Some((thread, _)) = threads.last_mut() {
                thread.end = End::Whole;
            }
        } else if line.starts_with("note: ") {
            finish(&mut threads, said.take());
            stack = false;
        } else if let Some(said) = &mut said {
            if said.len() < MAX_SAID {
                said.push(line);
            }
        } else if stack {
            if let Some(at) = line.trim_start().strip_prefix("at ") {
                if thread.frames.len() > 1
                    && let Some(last) = thread.frames.last_mut()
                {
                    last.source = last.source.take().or_else(|| source(at));
                }
            } else if let Some((address, function)) = call(line) {
                if thread.frames.len() > MAX_FRAMES {
                    thread.end = End::TooDeep;
                    continue;
                }
                thread.frames.push(Frame {
                    address,
                    module: None,
                    place: None,
                    function: Some(function),
                    source: None,
                    inlined: false,
                });
            } else {
                stack = false;
            }
        }
    }
    finish(&mut threads, said);
    for (thread, _) in &mut threads {
        // The place of the panic, when the stack has it too.
        let [place, stack @ ..] = thread.frames.as_slice() else {
            continue;
        };
        if stack.iter().any(|f| same_place(&place.source, &f.source)) {
            thread.frames.remove(0);
        }
    }
    let first = threads.first()?.1.clone();
    Some(Crash {
        kind: Kind::Report,
        program: String::new(),
        process: None,
        cause: Some(Cause {
            name: first,
            address: None,
        }),
        threads: threads.into_iter().map(|t| t.0).collect(),
        modules: Vec::new(),
        cut,
    })
}

/// `src/till.rs` and `./src/till.rs` are one file.
fn same_place(a: &Option<(String, u32)>, b: &Option<(String, u32)>) -> bool {
    let plain = |path: &str| path.trim_start_matches("./").to_owned();
    matches!((a, b), (Some(a), Some(b)) if a.1 == b.1 && plain(&a.0) == plain(&b.0))
}

fn finish(threads: &mut [(Thread, String)], said: Option<Vec<&str>>) {
    if let (Some(said), Some((_, of))) = (said, threads.last_mut()) {
        let short = |l: &&str| l.chars().take(MAX_LINE).collect::<String>();
        let all: Vec<String> = said.iter().map(short).collect();
        *of = all.join("\n").trim().to_owned();
    }
}
