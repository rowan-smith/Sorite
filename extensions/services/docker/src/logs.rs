//! What a container writes: one `docker container logs --follow` for each
//! stream somebody has open.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime};

use ide_contracts::services::{
    ConnectionContext, ExecOutput, ExecRequest, LineSink, MAX_STREAM_LINES, StreamLine,
};
use ide_contracts::{ContractError, LineLevel, ProgramCall};

/// Lines of Docker's own kept to say why it ended.
const MAX_WORDS: usize = 5;

/// A line as Docker writes it with `--timestamps`: when, a space, the
/// text. Without a time it is Docker's own.
fn parts(line: &str) -> (Option<SystemTime>, &str) {
    let (time, text) = line.split_once(' ').unwrap_or((line.trim_end(), ""));
    match instant(time) {
        Some(at) => (Some(at), text),
        None => (None, line),
    }
}

/// `2026-12-26T15:25:06.585044456Z`: always in UTC.
fn instant(text: &str) -> Option<SystemTime> {
    let (day, time) = text.strip_suffix('Z')?.split_once('T')?;
    let number = |t: &str, digits: usize| -> Option<u64> {
        (t.len() == digits && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse().ok())
            .flatten()
    };
    let mut day = day.split('-');
    let (year, month, date) = (
        number(day.next()?, 4)?,
        number(day.next()?, 2)?,
        number(day.next()?, 2)?,
    );
    let (whole, part) = time.split_once('.').unwrap_or((time, "0"));
    let mut whole = whole.split(':');
    let (hour, minute, second) = (
        number(whole.next()?, 2)?,
        number(whole.next()?, 2)?,
        number(whole.next()?, 2)?,
    );
    let sound = day.next().is_none()
        && whole.next().is_none()
        && year >= 1970
        && (1..=12).contains(&month)
        && (1..=31).contains(&date)
        && hour < 24
        && minute < 60
        && second <= 60
        && (1..=9).contains(&part.len());
    if !sound {
        return None;
    }
    let nanos = number(part, part.len())? * 10_u64.pow(9 - u32::try_from(part.len()).ok()?);
    // Days since 1970, with a year that begins in March so that the odd
    // day comes last.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + date - 1;
    let days = days.checked_sub(719_468)?;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds) + Duration::from_nanos(nanos))
}

/// How long lines wait for older ones. A container's two outputs come
/// through two pipes, and only their times say which was first.
const GATHER: Duration = Duration::from_millis(50);
/// With this many waiting, they do not.
const MAX_GATHERED: usize = 1000;

/// Lines that wait to be put in order.
#[derive(Default)]
struct Gathered {
    lines: Vec<StreamLine>,
    /// The last of Docker's own words, which say why it ended.
    words: Vec<String>,
    ended: bool,
}

struct Order {
    gathered: Mutex<Gathered>,
    changed: Condvar,
    /// Each line begins with the name of its container.
    named: bool,
    to: LineSink,
}

impl Order {
    fn new(to: LineSink, named: bool) -> Self {
        Self {
            gathered: Mutex::default(),
            changed: Condvar::new(),
            named,
            to,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Gathered> {
        self.gathered.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn add(&self, level: LineLevel, line: &str) {
        let line = line.trim_end_matches(['\n', '\r']);
        // `web-1  | 2026-12-26T15:25:06.585044456Z the text`
        let (name, rest) = if self.named {
            line.split_once(" | ").unwrap_or(("", line))
        } else {
            ("", line)
        };
        let (at, text) = parts(rest);
        let text = match name.trim_end() {
            "" => text.to_owned(),
            name => format!("{name} | {text}"),
        };
        let mut gathered = self.lock();
        if at.is_none() && level == LineLevel::Error {
            if gathered.words.len() == MAX_WORDS {
                gathered.words.remove(0);
            }
            gathered.words.push(text);
            return;
        }
        // A line without a time belongs to the one before it.
        let at = at.or_else(|| gathered.lines.last().and_then(|l| l.at));
        gathered.lines.push(StreamLine { level, at, text });
        if gathered.lines.len() >= MAX_GATHERED {
            self.give(&mut gathered);
        } else if gathered.lines.len() == 1 {
            self.changed.notify_all();
        }
    }

    /// Lines of one output with the same time keep their order.
    fn give(&self, gathered: &mut Gathered) {
        gathered.lines.sort_by_key(|l| l.at);
        for line in gathered.lines.drain(..) {
            self.to.push(line.level, line.at, &line.text);
        }
    }

    /// Give lines on a moment after the first of them came, until the end.
    fn run(&self) {
        let mut gathered = self.lock();
        while !gathered.ended {
            if gathered.lines.is_empty() {
                gathered = self
                    .changed
                    .wait(gathered)
                    .unwrap_or_else(|p| p.into_inner());
                continue;
            }
            gathered = self
                .changed
                .wait_timeout_while(gathered, GATHER, |g| !g.ended)
                .unwrap_or_else(|p| p.into_inner())
                .0;
            self.give(&mut gathered);
        }
        self.give(&mut gathered);
    }

    /// No more lines come. Returns Docker's own words.
    fn end(&self) -> Vec<String> {
        let mut gathered = self.lock();
        gathered.ended = true;
        self.changed.notify_all();
        std::mem::take(&mut gathered.words)
    }
}

/// Follow a container until it ends or nobody looks any more.
pub fn follow(to: &ConnectionContext, id: &str, lines: &LineSink) -> Result<(), ContractError> {
    let args = [
        "--follow".to_owned(),
        "--timestamps".to_owned(),
        format!("--tail={MAX_STREAM_LINES}"),
        id.to_owned(),
    ];
    let request = ExecRequest::new(ProgramCall::new("logs", args));
    follow_with(to, request, false, lines)
}

/// Follow every container of a Compose project, or of one of its services.
pub fn follow_project(
    to: &ConnectionContext,
    project: &str,
    service: Option<&str>,
    lines: &LineSink,
) -> Result<(), ContractError> {
    let (call, body) = crate::compose::logs(to, project, service, MAX_STREAM_LINES)?;
    let request = ExecRequest {
        body: Some(body),
        ..ExecRequest::new(call)
    };
    follow_with(to, request, true, lines)
}

fn follow_with(
    to: &ConnectionContext,
    request: ExecRequest,
    named: bool,
    lines: &LineSink,
) -> Result<(), ContractError> {
    let order = Arc::new(Order::new(lines.clone(), named));
    // Each line is taken as soon as it is there. Both outputs of the
    // program do so, one at a time, so that each keeps its order.
    let from: Arc<OnceLock<LineSink>> = Arc::default();
    let sink = {
        let (from, order) = (Arc::downgrade(&from), Arc::clone(&order));
        let turn = Mutex::new(());
        LineSink::new(
            Arc::new(move || {
                let _turn = turn.lock().unwrap_or_else(|p| p.into_inner());
                let Some(from) = from.upgrade() else { return };
                let Some(from) = from.get() else { return };
                for line in from.take().lines {
                    order.add(line.level, &line.text);
                }
            }),
            Box::new(|line| Some(line.to_owned())),
        )
    };
    let _ = from.set(sink.clone());
    let (end, words) = std::thread::scope(|threads| {
        threads.spawn(|| order.run());
        let end = to.program.run(ExecRequest {
            output: ExecOutput::Lines(sink),
            ..request
        });
        (end, order.end())
    });
    if end?.code != Some(0) {
        return Err(crate::inspect::said(
            "Docker could not read its logs",
            &words,
        ));
    }
    for line in words {
        lines.push(LineLevel::Error, None, &line);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(text: &str) -> Option<u64> {
        let at = instant(text)?;
        Some(at.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs())
    }

    #[test]
    fn a_time_is_read_as_docker_writes_it() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-02-29T00:00:00Z"), Some(951_782_400));
        assert_eq!(seconds("2000-03-01T00:00:00.5Z"), Some(951_868_800));
        assert_eq!(
            seconds("2026-12-26T15:25:06.585044456Z"),
            Some(1_798_298_706)
        );
        assert_eq!(seconds("2100-01-01T00:00:00Z"), Some(4_102_444_800));
        let at = instant("1970-01-01T00:00:01.25Z").unwrap();
        assert_eq!(
            at.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
            1250
        );
        for wrong in [
            "",
            "Z",
            "Error",
            "2026-12-26",
            "2026-13-01T00:00:00Z",
            "2026-12-26T15:25:06",
            "2026-12-26T15:25:06.Z",
            "2026-12-26T15:25:06.1234567890Z",
            "1969-12-31T00:00:00Z",
            "2026-12-26T15:25:+6Z",
            "2026-12-26T24:00:00Z",
        ] {
            assert_eq!(instant(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn lines_come_in_the_order_they_were_written_in() {
        let told = LineSink::new(Arc::new(|| {}), Box::new(|l| Some(l.to_owned())));
        let order = Order::new(told.clone(), false);
        for (level, text) in [
            (LineLevel::Normal, "2026-12-26T15:25:06.1Z  one\r\n"),
            (LineLevel::Normal, "2026-12-26T15:25:06.3Z three\n"),
            (LineLevel::Normal, "2026-12-26T15:25:06.3Z \n"),
            (LineLevel::Error, "2026-12-26T15:25:06.2Z two\n"),
            (LineLevel::Error, "Error response from daemon: no\n"),
        ] {
            order.add(level, text);
        }
        assert!(!told.has_lines(), "they wait for each other");
        assert_eq!(order.end(), ["Error response from daemon: no"]);
        order.run();
        let lines = told.take().lines;
        let texts: Vec<_> = lines.iter().map(|l| (l.level, l.text.as_str())).collect();
        assert_eq!(
            texts,
            [
                (LineLevel::Normal, " one"),
                (LineLevel::Error, "two"),
                (LineLevel::Normal, "three"),
                (LineLevel::Normal, ""),
            ]
        );
        assert!(lines.iter().all(|l| l.at.is_some()));
    }

    #[test]
    fn lines_of_several_containers_keep_their_names_and_come_in_order() {
        let told = LineSink::new(Arc::new(|| {}), Box::new(|l| Some(l.to_owned())));
        let order = Order::new(told.clone(), true);
        for text in [
            "web-1     | 2026-12-26T15:25:06.3Z a | b\n",
            "longer-1  | 2026-12-26T15:25:06.1Z first\n",
        ] {
            order.add(LineLevel::Normal, text);
        }
        order.end();
        order.run();
        let lines = told.take().lines;
        let texts: Vec<_> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["longer-1 | first", "web-1 | a | b"]);
    }

    /// A flood does not wait, and what comes alone does not wait long.
    #[test]
    fn many_lines_go_on_at_once_and_one_after_a_moment() {
        let told = LineSink::new(Arc::new(|| {}), Box::new(|l| Some(l.to_owned())));
        let order = Order::new(told.clone(), false);
        for i in 0..MAX_GATHERED {
            order.add(LineLevel::Normal, &format!("2026-12-26T15:25:06Z {i}"));
        }
        assert_eq!(told.take().lines.len(), MAX_GATHERED);
        std::thread::scope(|threads| {
            threads.spawn(|| order.run());
            order.add(LineLevel::Normal, "2026-12-26T15:25:07Z alone");
            while !told.has_lines() {
                std::thread::yield_now();
            }
            order.end();
        });
    }
}
