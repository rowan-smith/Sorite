//! Where every thread of a paused program is, and what the blocked ones
//! wait for (P4-037).
//!
//! The place comes from the debugger. What a thread waits for is worked
//! out here from the functions on its call stack, and the text says so.
//! Which thread holds a lock is not known: no debugger reports it.

use std::path::Path;

use ide_core::debug::{DebugSession, Frame, FrameHint, StackState};
use ide_core::languages::concurrency::{Tasks, Wait, WaitRule, wait_of};

/// Threads whose call stacks are read for one stop.
pub const MAX_STACKS: usize = 64;
const STACKS_AT_ONCE: usize = 8;

/// What the call stack of a thread says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// The function and line, in the open folders where there is one.
    pub at: String,
    /// The wait, and the function it was worked out from.
    pub wait: Option<(Wait, String)>,
}

/// Read a thread's call stack. `own` says whether a file is in an open
/// folder.
pub fn place(frames: &[Frame], rules: &[WaitRule], own: impl Fn(&Path) -> bool) -> Place {
    let frames: Vec<&Frame> = (frames.iter())
        .filter(|f| f.hint != FrameHint::Label)
        .collect();
    let first_own = (frames.iter()).position(|f| f.path.as_deref().is_some_and(&own));
    // Below the program's own code only the function it called blocks:
    // a wait further out belongs to a caller that is not waiting now.
    let library = &frames[..first_own.unwrap_or(frames.len())];
    let wait = (library.iter().rev())
        .find_map(|f| wait_of(rules, &f.name).map(|w| (w, short(&f.name).to_owned())));
    let shown = first_own.or(if frames.is_empty() { None } else { Some(0) });
    Place {
        at: shown.map(|i| frame_text(frames[i])).unwrap_or_default(),
        wait,
    }
}

fn frame_text(frame: &Frame) -> String {
    let file = (frame.path.as_deref())
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .or_else(|| frame.source_name.clone());
    match file {
        Some(file) if frame.line > 0 => format!("{}, {file}:{}", short(&frame.name), frame.line),
        _ => short(&frame.name).to_owned(),
    }
}

/// A function's name without its argument list.
fn short(name: &str) -> &str {
    match name.rfind('(') {
        Some(at) if at > 0 && name.ends_with(')') => &name[..at],
        _ => name,
    }
}

/// The Threads tab beyond the list of threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Concurrency {
    /// Threads whose call stack was not asked for in this stop.
    pub unread: Vec<i64>,
    /// What the list does not say, and why.
    pub notes: Vec<String>,
    pub tasks: TaskSection,
}

/// The program's tasks, as far as they were asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TaskSection {
    /// This debugger's language offers none.
    #[default]
    Unavailable,
    /// Not read in this stop; what reading them runs.
    Ask(String),
    Reading,
    Failed(String),
    Read(TaskTable),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskTable {
    pub rows: Vec<TaskRow>,
    pub notes: Vec<String>,
}

/// One task: its name, where it is and its state or what it waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub name: String,
    pub at: String,
    pub waits: String,
    /// The functions from the task's own to the innermost, for a tooltip.
    pub chain: Vec<String>,
    /// Where the row opens in the editor.
    pub open: Option<(std::path::PathBuf, u32)>,
}

pub fn task_table(tasks: &Tasks, own: impl Fn(&Path) -> bool) -> TaskTable {
    let name = |i: &usize| tasks.tasks.get(*i).map(|t| t.name.clone());
    let rows = tasks.tasks.iter().map(|task| {
        let step = |f: &ide_core::languages::concurrency::TaskFrame| {
            let file = f.file.as_deref().and_then(Path::file_name);
            match file {
                Some(file) if f.line > 0 => {
                    format!("{}, {}:{}", f.function, file.to_string_lossy(), f.line)
                }
                _ => f.function.clone(),
            }
        };
        // The innermost step in the person's own code says most.
        let shown = (task.chain.iter().rev())
            .find(|f| f.file.as_deref().is_some_and(&own))
            .or(task.chain.last());
        let others: Vec<String> = task.waits_for.iter().filter_map(name).collect();
        let waits = if task.current {
            "paused here".to_owned()
        } else if !others.is_empty() {
            format!("waits for {}", others.join(", "))
        } else {
            match (&task.awaits, task.chain.last()) {
                (Some(_), Some(f)) if Some(f) != shown => format!("waits for {}", f.function),
                (Some(kind), _) => format!("waits for a {kind}"),
                (None, _) => "ready to run".to_owned(),
            }
        };
        TaskRow {
            name: task.name.clone(),
            at: shown.map(step).unwrap_or_default(),
            waits,
            chain: task.chain.iter().map(step).collect(),
            open: shown.and_then(|f| Some((f.file.clone()?, f.line))),
        }
    });
    let rows = rows.collect();
    let mut notes = Vec::new();
    if let Some(circle) = tasks.circle() {
        let names: Vec<String> = circle
            .iter()
            .chain(circle.first())
            .filter_map(name)
            .collect();
        notes.push(format!(
            "These tasks wait for each other, so none of them can go on: {}.",
            names.join(" waits for ")
        ));
    }
    if tasks.dropped > 0 {
        notes.push(format!("{} more tasks are not shown.", tasks.dropped));
    }
    TaskTable { rows, notes }
}

/// What the call stacks of all threads do not say.
pub fn notes(
    rules: &[WaitRule],
    threads: usize,
    waits: &[Option<Wait>],
    on_request: Option<&str>,
) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(why) = on_request {
        notes.push(why.to_owned());
    } else if threads > MAX_STACKS {
        notes.push(format!(
            "Only the first {MAX_STACKS} threads' call stacks are read."
        ));
    }
    if rules.is_empty() {
        notes.push("What a blocked thread waits for is not shown for this language.".into());
        return notes;
    }
    if waits.iter().any(Option::is_some) {
        notes.push("Waits are worked out from the functions on each call stack.".into());
    }
    if waits.iter().filter(|w| **w == Some(Wait::Lock)).count() > 1 {
        notes.push(
            "Several threads wait for a lock. The debugger doesn't say who holds one.".into(),
        );
    }
    notes
}

/// The threads to read next: a few at a time, so that a program with many
/// threads leaves room for the person's own requests. None when the
/// debugger can end at one (`on_request` says why).
pub fn next_unread(session: &DebugSession, on_request: Option<&str>) -> Vec<i64> {
    if on_request.is_some() {
        return Vec::new();
    }
    let threads = || session.threads().iter().take(MAX_STACKS).map(|t| t.id);
    if threads().any(|t| session.thread_stack(t) == Some(&StackState::Loading)) {
        return Vec::new();
    }
    let unread = threads().filter(|t| session.thread_stack(*t).is_none());
    unread.take(STACKS_AT_ONCE).collect()
}

/// The text beside a thread whose stack is still coming or failed.
pub fn state_text(state: Option<&StackState>) -> &'static str {
    match state {
        Some(StackState::Loading) => "reading its call stack…",
        Some(StackState::Failed(_)) => "its call stack is unavailable",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::languages::concurrency::{NATIVE_WAITS, Task, TaskFrame};
    use std::path::PathBuf;

    fn frame(name: &str, path: Option<&str>, line: u32) -> Frame {
        Frame {
            id: 1,
            name: name.into(),
            path: path.map(PathBuf::from),
            source_name: None,
            source_reference: None,
            line,
            column: 1,
            hint: FrameHint::Normal,
            instruction_pointer: None,
        }
    }

    fn own(path: &Path) -> bool {
        path.starts_with("/w")
    }

    /// The innermost functions of these stacks, as LLDB gave them in CI run
    /// 51934386120, name a condition and a semaphore.
    #[test]
    fn what_the_system_does_innermost_is_not_what_a_thread_waits_for() {
        let wait = |names: &[&str]| {
            let mut frames: Vec<Frame> = names.iter().map(|n| frame(n, None, 0)).collect();
            frames.push(frame("main", Some("/w/main"), 5));
            place(&frames, NATIVE_WAITS, own).wait.map(|(w, _)| w)
        };
        // C++ on Windows
        let lock = [
            "NtWaitForAlertByThreadId",
            "RtlSleepConditionVariableSRW",
            "RtlAcquireSRWLockExclusive",
            "_Mtx_lock",
            "void std::_Mutex_base::lock(void)",
        ];
        assert_eq!(wait(&lock), Some(Wait::Lock));
        // Rust on macOS
        let park = [
            "semaphore_wait_trap",
            "_dispatch_semaphore_wait_slow",
            "<std::sys::sync::thread_parking::darwin::Parker>::park [opt]",
        ];
        for (called, is) in [
            ("<std::sync::mpsc::Receiver<i32>>::recv", Wait::Message),
            ("<std::sync::poison::rwlock::RwLock<i32>>::read", Wait::Lock),
            ("std::thread::functions::park [opt]", Wait::Wake),
        ] {
            assert_eq!(wait(&[&park[..], &[called]].concat()), Some(is));
        }
    }

    #[test]
    fn a_wait_is_the_function_the_programs_own_code_called() {
        // As LLDB lists std::thread::join.
        let frames = [
            frame("__futex_abstimed_wait_common64", None, 0),
            frame("__pthread_clockjoin_ex", None, 0),
            frame("std::thread::join()", None, 0),
            frame("work", Some("/w/a.cpp"), 7),
            // A caller that has a lock is not what it waits for.
            frame("std::mutex::lock()", None, 0),
        ];
        let join = Some((Wait::Thread, "std::thread::join".into()));
        let seen = place(&frames, NATIVE_WAITS, own);
        assert_eq!(seen.at, "work, a.cpp:7");
        assert_eq!(seen.wait, join);
        // The system's own frames have no names without its debug symbols.
        let bare = [
            frame("___lldb_unnamed_symbol_98d50", None, 0),
            frame("std::thread::join()", None, 0),
            frame("work", Some("/w/a.cpp"), 7),
        ];
        assert_eq!(place(&bare, NATIVE_WAITS, own).wait, join);
    }

    #[test]
    fn a_running_thread_waits_for_nothing() {
        let frames = [frame("work", Some("/w/a.cpp"), 7)];
        assert_eq!(place(&frames, NATIVE_WAITS, own).wait, None);
        assert_eq!(place(&[], NATIVE_WAITS, own), Place::default());
    }

    #[test]
    fn a_task_shows_its_own_line_and_the_tasks_it_waits_for() {
        let task = |name: &str, chain: &[(&str, &str, u32)], waits_for: &[usize]| Task {
            name: name.into(),
            current: false,
            chain: (chain.iter())
                .map(|(function, file, line)| TaskFrame {
                    function: (*function).into(),
                    file: Some(file.into()),
                    line: *line,
                })
                .collect(),
            awaits: Some("Future".into()),
            waits_for: waits_for.to_vec(),
        };
        let tasks = Tasks {
            tasks: vec![
                task("main", &[("main", "/w/a.py", 3)], &[1]),
                task(
                    "job",
                    &[("job", "/w/a.py", 9), ("sleep", "/py/tasks.py", 700)],
                    &[],
                ),
                task("a", &[("a", "/w/a.py", 5)], &[3]),
                task("b", &[("b", "/w/a.py", 6)], &[2]),
            ],
            dropped: 2,
        };
        let table = task_table(&tasks, own);
        assert_eq!(table.rows[0].waits, "waits for job");
        assert_eq!(table.rows[1].at, "job, a.py:9");
        assert_eq!(table.rows[1].waits, "waits for sleep");
        assert!(
            table.notes[0].contains("a waits for b waits for a"),
            "{table:?}"
        );
        assert!(table.notes[1].starts_with("2 more"));
    }

    #[test]
    fn what_is_not_known_is_said() {
        let lock = Some(Wait::Lock);
        assert!(notes(&[], 1, &[None], None)[0].contains("not shown"));
        assert!(notes(NATIVE_WAITS, 2, &[None, None], None).is_empty());
        assert_eq!(notes(NATIVE_WAITS, 2, &[lock, lock], None).len(), 2);
    }
}
