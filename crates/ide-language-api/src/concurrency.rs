//! What a language's debugger can say about blocked threads and about
//! tasks (contract 3.42, P4-037).
//!
//! Two kinds of statement, never mixed. What a thread waits for is
//! *derived* from the names of the functions on its call stack, which every
//! adapter lists without running program code. Tasks are *observed*: the
//! runtime itself lists them, through one expression the person asks for,
//! because evaluating one runs code in the paused program.

/// What a blocked thread waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Lock,
    Condition,
    Semaphore,
    /// Another thread's end.
    Thread,
    /// A result another thread or task will give.
    Result,
    /// A message of a channel or queue.
    Message,
    Time,
    /// A file, socket or other device.
    Io,
    /// To be woken by another thread, for a reason of the program's own.
    Wake,
}

impl Wait {
    /// Completes "waiting for …".
    pub fn text(self) -> &'static str {
        match self {
            Self::Lock => "a lock",
            Self::Condition => "a condition",
            Self::Semaphore => "a semaphore",
            Self::Thread => "another thread to end",
            Self::Result => "a result",
            Self::Message => "a message",
            Self::Time => "time to pass",
            Self::Io => "input or output",
            Self::Wake => "another thread to wake it",
        }
    }
}

/// A function that blocks: its name contains every one of `parts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitRule {
    pub parts: &'static [&'static str],
    pub wait: Wait,
}

/// The wait `function` stands for, by the first rule that fits.
pub fn wait_of(rules: &[WaitRule], function: &str) -> Option<Wait> {
    // Windows' own library exports few names, so a debugger without its
    // symbols gives the nearest one: this stands above a lock too. What is
    // really waited for is the next frame that says something.
    if function.contains("RtlSleepConditionVariable") {
        return None;
    }
    rules
        .iter()
        .find(|r| r.parts.iter().all(|p| function.contains(p)))
        .map(|r| r.wait)
}

const fn rule(parts: &'static [&'static str], wait: Wait) -> WaitRule {
    WaitRule { parts, wait }
}

/// The blocking functions of the systems' own libraries, which C, C++ and
/// Rust programs end in. The Linux names were read from LLDB and GDB; the
/// macOS and Windows ones are the systems' documented functions.
pub const NATIVE_WAITS: &[WaitRule] = &[
    // Rust's standard library, whose locks and channels call the system
    // directly
    rule(&["sync::mutex", "::lock"], Wait::Lock),
    rule(&["sync::poison::mutex", "::lock"], Wait::Lock),
    rule(&["sync::rwlock", "::read"], Wait::Lock),
    rule(&["sync::rwlock", "::write"], Wait::Lock),
    rule(&["sync::condvar", "::wait"], Wait::Condition),
    rule(&["sync::poison::condvar", "::wait"], Wait::Condition),
    rule(&["sync::barrier", "::wait"], Wait::Condition),
    rule(&["sync::mpsc", "::recv"], Wait::Message),
    rule(&["sync::mpsc", "::send"], Wait::Message),
    rule(&["thread::functions::park"], Wait::Wake),
    // Waiting for a thread, by the library's own function: the system's
    // one has no name where its debug symbols are not installed.
    rule(&["thread", "JoinHandle<", ">::join"], Wait::Thread),
    // C++'s, where they do the same
    rule(&["std::", "future", "::get"], Wait::Result),
    rule(&["std::", "future", "::wait"], Wait::Result),
    rule(&["std::counting_semaphore", "::acquire"], Wait::Semaphore),
    rule(&["std::thread::join("], Wait::Thread),
    rule(&["std::jthread::join("], Wait::Thread),
    // Linux (glibc)
    rule(&["pthread_mutex_lock"], Wait::Lock),
    rule(&["pthread_rwlock_"], Wait::Lock),
    rule(&["pthread_cond_"], Wait::Condition),
    rule(&["pthread_clockjoin"], Wait::Thread),
    rule(&["pthread_join"], Wait::Thread),
    rule(&["nanosleep"], Wait::Time),
    rule(&["sem_wait"], Wait::Semaphore),
    rule(&["epoll_wait"], Wait::Io),
    rule(&["__poll"], Wait::Io),
    rule(&["accept4"], Wait::Io),
    rule(&["__libc_read"], Wait::Io),
    rule(&["__libc_recv"], Wait::Io),
    // macOS
    rule(&["__psynch_mutexwait"], Wait::Lock),
    rule(&["__psynch_rw_"], Wait::Lock),
    rule(&["__psynch_cvwait"], Wait::Condition),
    rule(&["__semwait_signal"], Wait::Time),
    rule(&["semaphore_wait_trap"], Wait::Semaphore),
    rule(&["kevent"], Wait::Io),
    // Windows
    rule(&["EnterCriticalSection"], Wait::Lock),
    rule(&["AcquireSRWLock"], Wait::Lock),
    rule(&["SleepConditionVariable"], Wait::Condition),
    rule(&["NtDelayExecution"], Wait::Time),
];

/// How the paused program lists its own tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskQuery {
    /// Evaluated in the selected frame, only when the person asks. Its
    /// answer goes to [`crate::provider::LanguageProvider::read_tasks`].
    pub expression: String,
    /// What evaluating it runs, shown beside the button.
    pub runs: &'static str,
}

/// Where a task is suspended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFrame {
    pub function: String,
    pub file: Option<std::path::PathBuf>,
    /// 1-based; 0 when it is not known.
    pub line: u32,
}

/// A task of the program, as its runtime reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    /// The one that is running (paused with the program).
    pub current: bool,
    /// From the task's own function to the innermost it awaits.
    pub chain: Vec<TaskFrame>,
    /// The kind of object it awaits, when it is suspended.
    pub awaits: Option<String>,
    /// The listed tasks it waits for (positions in [`Tasks::tasks`]).
    pub waits_for: Vec<usize>,
}

/// The program's unfinished tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tasks {
    pub tasks: Vec<Task>,
    /// Tasks left out because there were more than the query returns.
    pub dropped: usize,
}

impl Tasks {
    /// A group of tasks that wait for each other in a circle, so that none
    /// of them can go on by itself: positions, in the order they wait.
    pub fn circle(&self) -> Option<Vec<usize>> {
        // Depth first, with the path that led to each task.
        let mut done = vec![false; self.tasks.len()];
        for start in 0..self.tasks.len() {
            let mut path: Vec<(usize, usize)> = vec![(start, 0)];
            while let Some((task, next)) = path.last_mut() {
                let task = *task;
                if done[task] {
                    path.pop();
                    continue;
                }
                let Some(&to) = self.tasks[task].waits_for.get(*next) else {
                    done[task] = true;
                    path.pop();
                    continue;
                };
                *next += 1;
                if to >= self.tasks.len() {
                    continue;
                }
                if let Some(at) = path.iter().position(|(t, _)| *t == to) {
                    return Some(path[at..].iter().map(|(t, _)| *t).collect());
                }
                path.push((to, 0));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks(waits: &[&[usize]]) -> Tasks {
        let task = |waits: &&[usize]| Task {
            name: String::new(),
            current: false,
            chain: Vec::new(),
            awaits: None,
            waits_for: waits.to_vec(),
        };
        Tasks {
            tasks: waits.iter().map(task).collect(),
            dropped: 0,
        }
    }

    #[test]
    fn a_circle_is_found_and_a_shared_wait_is_not_one() {
        // 0 waits for 1 and 2, which both wait for 3.
        assert_eq!(tasks(&[&[1, 2], &[3], &[3], &[]]).circle(), None);
        assert_eq!(tasks(&[&[1], &[2], &[1]]).circle(), Some(vec![1, 2]));
        assert_eq!(tasks(&[&[0]]).circle(), Some(vec![0]));
        // A position that does not exist is no task.
        assert_eq!(tasks(&[&[7]]).circle(), None);
    }

    #[test]
    fn the_functions_native_debuggers_name_are_known() {
        let of = |f: &str| wait_of(NATIVE_WAITS, f);
        assert_eq!(of("___pthread_mutex_lock"), Some(Wait::Lock));
        assert_eq!(of("__pthread_clockjoin_ex"), Some(Wait::Thread));
        assert_eq!(of("__GI___clock_nanosleep"), Some(Wait::Time));
        // Rust, as LLDB and as GDB write it.
        for name in [
            "<std::sync::poison::mutex::Mutex<i32>>::lock",
            "std::sync::poison::mutex::Mutex<i32>::lock<i32>",
            "<std::sys::sync::rwlock::futex::RwLock>::read_contended",
        ] {
            assert_eq!(of(name), Some(Wait::Lock), "{name}");
        }
        // LLDB on Windows, above a lock (CI 51934386120) and for a condition.
        assert_eq!(of("RtlSleepConditionVariableSRW"), None);
        assert_eq!(of("RtlAcquireSRWLockExclusive"), Some(Wait::Lock));
        assert_eq!(of("SleepConditionVariableSRW"), Some(Wait::Condition));
        let recv = "<std::sync::mpsc::Receiver<i32>>::recv";
        assert_eq!(of(recv), Some(Wait::Message));
        let park = "std::thread::functions::park";
        assert_eq!(of(park), Some(Wait::Wake));
        assert_eq!(of("std::future<int>::get()"), Some(Wait::Result));
        // Without the system's debug symbols (CI's Ubuntu).
        for name in [
            "<std::thread::join_handle::JoinHandle<()>>::join",
            "std::thread::join_handle::JoinHandle<()>::join<()>",
            "std::thread::join()",
        ] {
            assert_eq!(of(name), Some(Wait::Thread), "{name}");
        }
        assert_eq!(of("std::thread::join_handle::JoinInner<()>::new"), None);
        assert_eq!(of("main"), None);
        assert_eq!(of("shop::Mutexes::locked"), None);
    }
}
