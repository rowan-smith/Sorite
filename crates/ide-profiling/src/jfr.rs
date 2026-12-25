//! Java Flight Recorder events as the JDK's `jfr` tool prints them
//! (`jfr print --events … <file.jfr>`, with or without `--json`, Phase 3
//! 032, P4-025).
//!
//! The text is about fifty times smaller than the JSON, so Sorite asks for
//! it: whole stacks of a long recording fit the size that is read. Its
//! sizes and times have three digits. The JSON is read when imported.
//!
//! - `jdk.ExecutionSample`: one sample of a running Java thread; a
//!   recording with any is read as a CPU profile (sample counts).
//! - `jdk.ObjectAllocationSample` (P4-025): sampled allocations, each
//!   weighted with the bytes it stands for; a recording without execution
//!   samples but with these is read as an allocation profile (bytes), with
//!   the allocated class as the innermost frame.
//! - `jdk.GarbageCollection` and `jdk.JavaMonitorEnter` (P4-025): GC
//!   pauses and lock waits, kept as the profile's timeline.
//!
//! Stacks are printed innermost frame first. A stack the recorder cut at
//! its depth limit (`truncated`) is counted as incomplete. Samples name
//! their thread, which gives the per-thread shares.

use serde::Deserialize;

use crate::{Builder, EventKind, Format, Frame, Profile, ReadError, RuntimeEvent, Unit, err};

#[derive(Deserialize)]
struct File {
    recording: Recording,
}

#[derive(Deserialize)]
struct Recording {
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    values: Values,
}

#[derive(Default, Deserialize)]
struct Values {
    #[serde(rename = "stackTrace", default)]
    stack: Option<Stack>,
    #[serde(rename = "startTime", default)]
    start: Option<String>,
    #[serde(default)]
    duration: Option<String>,
    #[serde(rename = "sampledThread", default)]
    sampled_thread: Option<Thread>,
    #[serde(rename = "eventThread", default)]
    event_thread: Option<Thread>,
    /// Bytes an allocation sample stands for.
    #[serde(default)]
    weight: Option<u64>,
    #[serde(rename = "objectClass", default)]
    object_class: Option<Named>,
    #[serde(rename = "monitorClass", default)]
    monitor_class: Option<Named>,
    /// A collector's name (`G1New`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cause: Option<String>,
}

#[derive(Deserialize)]
struct Thread {
    #[serde(rename = "javaName", default)]
    java_name: Option<String>,
    #[serde(rename = "osName", default)]
    os_name: Option<String>,
}

impl Thread {
    fn name(&self) -> Option<&str> {
        self.java_name
            .as_deref()
            .or(self.os_name.as_deref())
            .filter(|n| !n.is_empty())
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Stack {
    #[serde(default)]
    truncated: bool,
    frames: Vec<RawFrame>,
}

#[derive(Deserialize)]
struct RawFrame {
    method: Method,
    #[serde(rename = "lineNumber", default)]
    line: Option<i64>,
}

#[derive(Deserialize)]
struct Method {
    #[serde(rename = "type")]
    owner: Named,
    name: String,
}

const EXECUTION: &str = "jdk.ExecutionSample";
const ALLOCATION: &str = "jdk.ObjectAllocationSample";
const GC: &str = "jdk.GarbageCollection";
const MONITOR: &str = "jdk.JavaMonitorEnter";

/// Whether `text` looks like `jfr print --json` output.
pub(crate) fn detect(start: &str) -> bool {
    let head = &start[..start.len().min(256)];
    head.contains("\"recording\"")
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let file: File = serde_json::from_str(text)
        .map_err(|e| ReadError(format!("not `jfr print --json` output: {e}")))?;
    build(&file.recording.events)
}

/// Whether `start` looks like `jfr print` output without `--json`.
pub(crate) fn detect_text(start: &str) -> bool {
    start
        .lines()
        .next()
        .is_some_and(|l| l.starts_with("jdk.") && l.ends_with(" {"))
}

/// Read `jfr print` output: events as `name {`, `field = value` lines and
/// `}`, a stack as `stackTrace = [`, one frame a line, and `]`.
pub(crate) fn read_text(text: &str) -> Result<Profile, ReadError> {
    let mut events: Vec<Event> = Vec::new();
    let mut open: Option<Event> = None;
    let mut stack: Option<Stack> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(trace) = &mut stack {
            match line {
                "]" => {
                    if let Some(event) = &mut open {
                        event.values.stack = stack.take();
                    }
                }
                // The recorder or the tool cut the stack here.
                "..." => trace.truncated = true,
                frame => trace.frames.extend(text_frame(frame)),
            }
            continue;
        }
        let Some(event) = &mut open else {
            if let Some(kind) = line.strip_suffix(" {") {
                open = Some(Event {
                    kind: kind.to_owned(),
                    values: Values::default(),
                });
            }
            continue;
        };
        if line == "}" {
            events.extend(open.take());
            continue;
        }
        let Some((name, value)) = line.split_once(" = ") else {
            continue;
        };
        let v = &mut event.values;
        match name {
            "stackTrace" if value == "[" => {
                stack = Some(Stack {
                    truncated: false,
                    frames: Vec::new(),
                });
            }
            "startTime" => v.start = text_instant(value),
            "duration" => v.duration = text_seconds(value).map(|s| format!("PT{s:.9}S")),
            "sampledThread" => v.sampled_thread = text_thread(value),
            "eventThread" => v.event_thread = text_thread(value),
            "weight" => v.weight = text_bytes(value),
            "objectClass" => v.object_class = text_class(value),
            "monitorClass" => v.monitor_class = text_class(value),
            "name" => v.name = quoted(value),
            "cause" => v.cause = quoted(value),
            _ => {}
        }
    }
    build(&events)
}

/// `java.util.HashSet.add(Object) line: 182`, or without a line.
fn text_frame(text: &str) -> Option<RawFrame> {
    let (method, rest) = text.split_once('(')?;
    let (owner, name) = method.rsplit_once('.')?;
    let line = rest
        .rsplit_once(" line: ")
        .and_then(|(_, n)| n.trim().parse().ok());
    Some(RawFrame {
        method: Method {
            owner: Named { name: owner.into() },
            name: name.into(),
        },
        line,
    })
}

/// `"main" (javaThreadId = 1)`; the name may have quotes of its own.
fn text_thread(value: &str) -> Option<Thread> {
    let name = value.rsplit_once(" (").map_or(value, |(name, _)| name);
    Some(Thread {
        java_name: quoted(name),
        os_name: None,
    })
}

fn quoted(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.to_owned())
}

/// `java.util.HashMap$Node[] (classLoader = bootstrap)`.
fn text_class(value: &str) -> Option<Named> {
    let name = value.split(" (").next()?;
    (name != "N/A").then(|| Named { name: name.into() })
}

/// `21:18:33.108 (2026-12-25)`, as the JSON writes an instant. Only the
/// distance between two of them is used, so the zone does not matter.
fn text_instant(value: &str) -> Option<String> {
    let (time, date) = value.split_once(" (")?;
    let time = time.replace(',', ".");
    Some(format!("{}T{time}Z", date.strip_suffix(')')?))
}

/// The numbers of `4.82 ms` or `1 m 3 s`, each with its unit's size.
fn measured(value: &str, unit: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    let mut words = value.split_whitespace();
    let mut total = None;
    while let Some(number) = words.next() {
        let n: f64 = number.replace(',', ".").parse().ok()?;
        total = Some(total.unwrap_or(0.0) + n * unit(words.next()?)?);
    }
    total.filter(|t: &f64| t.is_finite() && *t >= 0.0)
}

fn text_seconds(value: &str) -> Option<f64> {
    measured(value, |unit| {
        Some(match unit {
            "ns" => 1e-9,
            "us" | "µs" | "μs" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" | "min" => 60.0,
            "h" => 3600.0,
            "d" => 86_400.0,
            _ => return None,
        })
    })
}

fn text_bytes(value: &str) -> Option<u64> {
    let bytes = measured(value, |unit| {
        Some(match unit {
            "byte" | "bytes" => 1.0,
            "kB" | "KB" => 1024.0,
            "MB" => 1024.0 * 1024.0,
            "GB" => 1024.0 * 1024.0 * 1024.0,
            "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
            _ => return None,
        })
    })?;
    Some(bytes.round() as u64)
}

/// The profile of the printed events.
fn build(events: &[Event]) -> Result<Profile, ReadError> {
    let cpu = events.iter().any(|e| e.kind == EXECUTION);
    let allocations = !cpu && events.iter().any(|e| e.kind == ALLOCATION);
    if !cpu && !allocations {
        return err(
            "the recording has no execution or allocation samples (was the program too short-lived?)",
        );
    }
    let (sample_kind, unit) = if cpu {
        (EXECUTION, Unit::Samples)
    } else {
        (ALLOCATION, Unit::Bytes)
    };
    let mut b = Builder::new(Format::JfrJson, unit);
    let first = events
        .iter()
        .filter_map(|e| e.values.start.as_deref().and_then(instant_ns))
        .min();
    let mut stack = Vec::new();
    for event in events {
        let v = &event.values;
        if event.kind == sample_kind {
            let Some(trace) = &v.stack else {
                b.dropped(1);
                continue;
            };
            let weight = if cpu { 1 } else { v.weight.unwrap_or(0) };
            let mut cut = frames(&mut b, trace, &mut stack);
            if !cpu {
                let class = v
                    .object_class
                    .as_ref()
                    .map_or_else(|| "[unknown class]".to_owned(), |c| class_name(&c.name));
                match b.frame(Frame::new(&format!("new {class}"), None, None)) {
                    Some(id) => stack.push(id),
                    None => cut = true,
                }
            }
            if cut {
                b.dropped(1);
            }
            b.add(&stack, weight)?;
            let thread = if cpu {
                &v.sampled_thread
            } else {
                &v.event_thread
            };
            if let Some(name) = thread.as_ref().and_then(Thread::name) {
                b.thread(name, weight);
            }
        } else if event.kind == GC || event.kind == MONITOR {
            let (Some(start), Some(duration)) = (
                v.start.as_deref().and_then(instant_ns),
                v.duration.as_deref().and_then(duration_ns),
            ) else {
                continue;
            };
            let (kind, detail) = if event.kind == GC {
                let name = v.name.as_deref().unwrap_or("GC");
                let detail = match v.cause.as_deref() {
                    Some(cause) => format!("{name}: {cause}"),
                    None => name.to_owned(),
                };
                (EventKind::GcPause, detail)
            } else {
                let class = v
                    .monitor_class
                    .as_ref()
                    .map_or_else(|| "a monitor".to_owned(), |c| class_name(&c.name));
                (EventKind::LockWait, class)
            };
            let mut waited = Vec::new();
            if let Some(trace) = &v.stack {
                frames(&mut b, trace, &mut waited);
            }
            b.event(RuntimeEvent {
                kind,
                start_ns: start.saturating_sub(first.unwrap_or(start)),
                duration_ns: duration,
                thread: v
                    .event_thread
                    .as_ref()
                    .and_then(Thread::name)
                    .map(crate::clip),
                detail: crate::clip(&detail),
                stack: waited,
            });
        }
    }
    Ok(b.finish(None, None))
}

/// Fill `stack` (outermost first) from a printed trace; `true` when it
/// was cut.
fn frames(b: &mut Builder, trace: &Stack, stack: &mut Vec<u32>) -> bool {
    stack.clear();
    let mut cut = trace.truncated;
    for f in trace.frames.iter().rev() {
        // `java/lang/String` and nested `a/B$C`: shown with dots.
        let class = f.method.owner.name.replace('/', ".");
        let name = format!("{class}.{}", f.method.name);
        let line = f.line.and_then(|l| u32::try_from(l).ok());
        match b.frame(Frame::new(&name, None, line)) {
            Some(id) => stack.push(id),
            None => cut = true,
        }
    }
    cut
}

/// A class as JFR prints it (`java/lang/String`, `[B`,
/// `[Ljava/lang/Object;`), as Java writes it.
fn class_name(raw: &str) -> String {
    let dims = raw.chars().take_while(|c| *c == '[').count();
    let base = &raw[dims..];
    let base = if dims == 0 {
        base.replace('/', ".")
    } else {
        match base {
            "B" => "byte".into(),
            "C" => "char".into(),
            "D" => "double".into(),
            "F" => "float".into(),
            "I" => "int".into(),
            "J" => "long".into(),
            "S" => "short".into(),
            "Z" => "boolean".into(),
            other => other
                .strip_prefix('L')
                .and_then(|o| o.strip_suffix(';'))
                .unwrap_or(other)
                .replace('/', "."),
        }
    };
    format!("{base}{}", "[]".repeat(dims))
}

/// An ISO-8601 duration as JFR prints it (`PT0.004401379S`, `PT1M2.5S`).
fn duration_ns(text: &str) -> Option<u64> {
    let rest = text.strip_prefix("PT")?;
    let mut total = 0f64;
    let mut number = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' | '.' => number.push(c),
            'H' | 'M' | 'S' => {
                let n: f64 = number.parse().ok()?;
                number.clear();
                total += n * match c {
                    'H' => 3600.0,
                    'M' => 60.0,
                    _ => 1.0,
                };
            }
            _ => return None,
        }
    }
    (number.is_empty() && total.is_finite() && total >= 0.0).then(|| (total * 1e9).round() as u64)
}

/// An instant as JFR prints it (`2026-12-23T08:36:02.203229783Z`), in
/// nanoseconds since 1970 (UTC only; other offsets are not printed).
fn instant_ns(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':');
    let (h, min, sec) = (
        t.next()?.parse::<i64>().ok()?,
        t.next()?.parse::<i64>().ok()?,
        t.next()?,
    );
    let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let whole: i64 = whole.parse().ok()?;
    let frac_ns: i64 = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(9).collect();
        format!("{digits:0<9}").parse().ok()?
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + min * 60 + whole;
    u64::try_from(secs)
        .ok()?
        .checked_mul(1_000_000_000)?
        .checked_add(frac_ns as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"jdk.ExecutionSample {
  startTime = 21:18:33.217 (2026-12-25)
  sampledThread = "worker "a" (1)" (javaThreadId = 1)
  state = "STATE_RUNNABLE"
  stackTrace = [
    shop.Cart$Line.total(List, int) line: 12
    shop.Cart.<init>(int)
    shop.App.main(String[]) line: 4
  ]
}

jdk.JavaMonitorEnter {
  startTime = 21:18:34,217 (2026-12-25)
  duration = 602 ms
  monitorClass = java.lang.Object[] (classLoader = bootstrap)
  eventThread = "main" (javaThreadId = 1)
  stackTrace = [
    shop.App.main(String[]) line: 9
    ...
  ]
}
"#;

    #[test]
    fn the_printed_text_reads_like_the_json() {
        let p = crate::read(TEXT.as_bytes(), "recording.txt").unwrap();
        assert_eq!((p.format, p.unit), (Format::JfrJson, Unit::Samples));
        let names: Vec<&str> = p.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names[1..4],
            ["shop.App.main", "shop.Cart.<init>", "shop.Cart$Line.total"]
        );
        assert_eq!(p.frames[3].line, Some(12));
        assert_eq!(p.threads[0].name, "worker \"a\" (1)");
        let e = &p.timeline[0];
        assert_eq!((e.start_ns, e.duration_ns), (1_000_000_000, 602_000_000));
        assert_eq!(e.detail, "java.lang.Object[]");
    }

    #[test]
    fn printed_sizes_and_times_have_their_units() {
        assert_eq!(text_bytes("20.5 MB"), Some(21_495_808));
        assert_eq!(text_bytes("16 bytes"), Some(16));
        assert_eq!(text_bytes("16 crates"), None);
        assert_eq!(text_seconds("1 m 3 s"), Some(63.0));
        assert_eq!(text_seconds("4,5 s"), Some(4.5));
        assert_eq!(text_seconds("N/A"), None);
    }

    #[test]
    fn durations_instants_and_class_names_read_as_written() {
        assert_eq!(duration_ns("PT0.004401379S"), Some(4_401_379));
        assert_eq!(duration_ns("PT1M2.5S"), Some(62_500_000_000));
        assert_eq!(duration_ns("P1D"), None);
        assert_eq!(duration_ns("PT1X"), None);
        let a = instant_ns("2026-12-23T08:36:02.203229783Z").unwrap();
        let b = instant_ns("2026-12-23T08:36:03Z").unwrap();
        assert_eq!(b - a, 796_770_217);
        assert_eq!(instant_ns("1970-01-01T00:00:01Z"), Some(1_000_000_000));
        assert_eq!(instant_ns("2026-12-23T08:36:02+01:00"), None);
        assert_eq!(class_name("[B"), "byte[]");
        assert_eq!(class_name("[[Ljava/lang/String;"), "java.lang.String[][]");
        assert_eq!(class_name("java/util/ArrayList"), "java.util.ArrayList");
    }
}
