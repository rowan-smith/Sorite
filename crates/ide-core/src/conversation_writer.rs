//! Writes conversations to disk away from the session's thread (AW-013).
//!
//! A write is durable: the file and its folder are flushed, twice for each
//! message. That took 60 ms on a Windows runner, on the thread that also
//! answers typing. The store now hands over what changed and goes on; one
//! thread writes it, in order for each conversation: turns first, then the
//! record that says how many count.
//!
//! Changes to a conversation that wait are written once, in their newest
//! state. What waits is bounded by [`MAX_WAITING`] bytes: past it the
//! caller waits for the disk. What could not be written stays readable, is
//! reported once, and is tried again with the next change and at the end.
//! The thread starts with the first change and ends, everything written,
//! when the store closes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::conversation_store::{ConversationId, Meta, StoredTurn, write_conversation};

/// Text bytes that may wait to be written.
const MAX_WAITING: usize = 8 * 1024 * 1024;

type Turns = Arc<Vec<StoredTurn>>;
type Waker = Arc<dyn Fn() + Send + Sync>;
/// Puts one conversation on disk ([`write_conversation`]; tests bring a
/// disk of their own).
type Disk = Arc<dyn Fn(&Meta, &BTreeMap<u32, Turns>) -> std::io::Result<()> + Send + Sync>;

/// What of one conversation is not on disk yet.
#[derive(Debug, Clone)]
struct Change {
    meta: Meta,
    chunks: BTreeMap<u32, Turns>,
    /// Counts the changes merged into this one.
    version: u64,
    /// The last try failed: not tried again on its own.
    failed: bool,
}

impl Change {
    fn bytes(&self) -> usize {
        self.chunks.values().map(|t| bytes_of(t)).sum()
    }
}

fn bytes_of(turns: &[StoredTurn]) -> usize {
    turns.iter().map(|t| t.text.len()).sum()
}

#[derive(Debug, Default)]
struct State {
    waiting: BTreeMap<ConversationId, Change>,
    /// The conversation being written now.
    writing: Option<ConversationId>,
    /// Why a conversation is not saved, until it is.
    failures: BTreeMap<ConversationId, String>,
    /// `failures` changed since it was last asked for.
    news: bool,
    closing: bool,
}

impl State {
    fn next(&self) -> Option<ConversationId> {
        let ready = self.waiting.iter().find(|(_, c)| !c.failed);
        ready.map(|(id, _)| id.clone())
    }

    fn bytes(&self) -> usize {
        self.waiting.values().map(Change::bytes).sum()
    }
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    /// Something is ready to be written, or the store closes.
    ready: Condvar,
    /// A write ended.
    done: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_done<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.done.wait(state).unwrap_or_else(|e| e.into_inner())
    }
}

/// The writer of one store.
pub(crate) struct Writer {
    disk: Disk,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    waker: Option<Waker>,
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer")
            .field("started", &self.thread.is_some())
            .finish_non_exhaustive()
    }
}

impl Writer {
    pub(crate) fn new(dir: PathBuf, waker: Option<Waker>) -> Self {
        let write = move |meta: &Meta, chunks: &BTreeMap<u32, Turns>| {
            write_conversation(&dir, meta, chunks)
        };
        Self::to(Arc::new(write), waker)
    }

    fn to(disk: Disk, waker: Option<Waker>) -> Self {
        Self {
            disk,
            shared: Arc::default(),
            thread: None,
            waker,
        }
    }

    /// Write `meta`, and `turns` as its chunk of that number. Returns at
    /// once unless too much waits already.
    pub(crate) fn save(&mut self, meta: &Meta, turns: Option<(u32, Turns)>) {
        let mut state = self.shared.lock();
        while state.bytes() > MAX_WAITING && state.next().is_some() {
            state = self.shared.wait_done(state);
        }
        let change = state
            .waiting
            .entry(meta.id.clone())
            .or_insert_with(|| Change {
                meta: meta.clone(),
                chunks: BTreeMap::new(),
                version: 0,
                failed: false,
            });
        change.meta = meta.clone();
        change.chunks.extend(turns);
        change.version += 1;
        // The disk may be back for the others as well.
        for change in state.waiting.values_mut() {
            change.failed = false;
        }
        drop(state);
        self.start();
        self.shared.ready.notify_one();
    }

    fn start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let (disk, waker) = (Arc::clone(&self.disk), self.waker.clone());
        let work = move || {
            while write_next(&shared, &disk, true) {
                if let Some(waker) = waker.as_ref().filter(|_| shared.lock().news) {
                    waker();
                }
            }
        };
        let thread = std::thread::Builder::new().name("conversations".into());
        match thread.spawn(work) {
            Ok(thread) => self.thread = Some(thread),
            // Without a thread the caller writes, as it always did.
            Err(_) => while write_next(&self.shared, &self.disk, false) {},
        }
    }

    /// What is not on disk yet, to read it from another thread too.
    pub(crate) fn waiting_chunks(&self) -> Waiting {
        Waiting(Arc::clone(&self.shared))
    }

    /// Forget what waits for `id`, and return once nothing of it is being
    /// written: its files can go.
    pub(crate) fn forget(&self, id: &ConversationId) {
        let mut state = self.shared.lock();
        state.waiting.remove(id);
        state.failures.remove(id);
        while state.writing.as_ref() == Some(id) {
            state = self.shared.wait_done(state);
        }
        state.waiting.remove(id);
    }

    /// Wait until everything was written or failed.
    pub(crate) fn flush(&self) {
        let mut state = self.shared.lock();
        while state.writing.is_some() || state.next().is_some() {
            state = self.shared.wait_done(state);
        }
    }

    /// Whether everything is on disk.
    pub(crate) fn is_clean(&self) -> bool {
        self.shared.lock().waiting.is_empty()
    }

    /// Whether what is not saved changed since the last call.
    pub(crate) fn news(&self) -> bool {
        std::mem::take(&mut self.shared.lock().news)
    }

    /// Why conversations are not saved, one line each.
    pub(crate) fn failures(&self) -> Vec<String> {
        self.shared.lock().failures.values().cloned().collect()
    }
}

/// The chunks of a [`Writer`] that are not on disk yet.
pub(crate) struct Waiting(Arc<Shared>);

impl Waiting {
    pub(crate) fn get(&self, id: &ConversationId, chunk: u32) -> Option<Turns> {
        let state = self.0.lock();
        state.waiting.get(id)?.chunks.get(&chunk).cloned()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.closing = true;
        // One last try for what failed.
        for change in state.waiting.values_mut() {
            change.failed = false;
        }
        drop(state);
        self.shared.ready.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        for failure in self.failures() {
            log::warn!("conversation store: {failure}");
        }
    }
}

/// Write the next conversation. False when there is none and the store
/// closes (or `wait` is off).
fn write_next(shared: &Shared, disk: &Disk, wait: bool) -> bool {
    let mut state = shared.lock();
    let (id, change) = loop {
        if let Some(id) = state.next() {
            let change = state.waiting[&id].clone();
            break (id, change);
        }
        if state.closing || !wait {
            return false;
        }
        state = shared.ready.wait(state).unwrap_or_else(|e| e.into_inner());
    };
    state.writing = Some(id.clone());
    drop(state);
    let result = disk(&change.meta, &change.chunks);
    let mut state = shared.lock();
    state.writing = None;
    // A change that came meanwhile stays, with every chunk: writing one a
    // second time is harmless.
    let same = state
        .waiting
        .get(&id)
        .is_some_and(|c| c.version == change.version);
    match result {
        Ok(()) => {
            if same {
                state.waiting.remove(&id);
            }
            if state.failures.remove(&id).is_some() {
                state.news = true;
            }
        }
        Err(why) => {
            if same && let Some(waiting) = state.waiting.get_mut(&id) {
                waiting.failed = true;
                let text = format!("\"{}\" is not saved: {why}", change.meta.title);
                state.failures.insert(id, text);
                state.news = true;
            }
        }
    }
    drop(state);
    shared.done.notify_all();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation_store::{ConversationId, TurnKind};
    use std::sync::mpsc;

    fn turns(n: usize) -> Turns {
        let turn = |i| StoredTurn {
            kind: TurnKind::Answer,
            at: 0,
            text: format!("turn {i}"),
        };
        Arc::new((0..n).map(turn).collect())
    }

    /// AW-013: whoever says something never waits for the disk. While one
    /// write takes its time, what comes after is readable at once and is
    /// then written together, in its newest state.
    #[test]
    fn a_slow_disk_holds_nobody_up_and_later_changes_are_written_once() {
        let (begun, started) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let written = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&written);
        let disk: Disk = Arc::new(move |_, chunks| {
            begun.send(()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            log.lock().unwrap().push(chunks[&0].len());
            Ok(())
        });
        let id = ConversationId::parse("a1").unwrap();
        let meta = Meta::new(id.clone(), "slow", "", 0);
        let mut writer = Writer::to(disk, None);
        writer.save(&meta, Some((0, turns(1))));
        started.recv().unwrap();
        // The disk is busy, and stays so: each of these returns.
        for n in 2..=50 {
            writer.save(&meta, Some((0, turns(n))));
        }
        let waiting = writer.waiting_chunks();
        assert_eq!(waiting.get(&id, 0).unwrap().len(), 50);
        assert!(written.lock().unwrap().is_empty() && !writer.is_clean());
        go.send(()).unwrap();
        go.send(()).unwrap();
        writer.flush();
        assert_eq!(*written.lock().unwrap(), [1, 50]);
        assert!(writer.is_clean() && waiting.get(&id, 0).is_none());
    }
}
