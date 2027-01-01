//! The icons of contributed packs as pixels (P4-035, ADR 0065): one
//! thread of its own reads, checks and draws them, never the frontend's
//! and never the core's background workers.
//!
//! - A frontend asks with [`IconImages::get`] while it paints. The answer
//!   is at once: the pixels, or [`IconImage::Pending`] and the built-in
//!   icon stands in. Asking is what orders the work; an icon nobody asks
//!   for any more is not drawn when the queue is full.
//! - The renderer cannot be interrupted. `ide_svg` bounds what it accepts,
//!   which is the protection. If a drawing still takes longer than
//!   [`WATCHDOG`], its pack is set aside for the session, and one new
//!   thread takes over; the stuck one is left to end and what it draws is
//!   thrown away.
//! - Everything kept is bounded, and pixels are found by the content of
//!   the file, so nothing of an earlier pack can be shown for another.
//! - No pack chosen and no picture of a document shown (P4E-032), no
//!   thread, no memory. Those pictures go the same way, as one more pack
//!   that has no folder.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ide_contracts::appearance::PackAsset;
pub use ide_svg::{MAX_PIXELS, Raster};

use crate::icon_packs::{LoadedPack, Variant};

/// Icons waiting to be drawn.
pub const MAX_PENDING: usize = 64;
/// New ones accepted in one frame.
pub const MAX_NEW_PER_FRAME: usize = 32;
/// Drawn pixels kept until the frontend has copied them, and for a while.
pub const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Files remembered as impossible to draw.
const MAX_FAILED: usize = 1024;
/// A drawing slower than this twice is not done again.
const SLOW: Duration = Duration::from_millis(50);
/// A drawing that takes this long has got past the bounds.
pub const WATCHDOG: Duration = Duration::from_secs(2);
/// How much longer it may take when the system says that the thread waited
/// for others most of that time: it is last in line on a busy machine.
const WAITING: u32 = 15;
/// The thread ends when nothing was asked for this long.
const IDLE: Duration = Duration::from_secs(10);
/// Problems kept for the diagnostics.
const MAX_PROBLEMS: usize = 20;

/// The answer to a frontend that paints.
#[derive(Debug, Clone)]
pub enum IconImage {
    Ready(Arc<Raster>),
    /// Being drawn; the waker says when to ask again.
    Pending,
    /// It cannot be drawn: the built-in icon stays.
    Failed,
}

type Digest = [u8; 32];
type Key = (Digest, u32);
/// Checks the bytes of a file and draws them at a size.
type Draw = dyn Fn(&[u8], u32) -> Result<Raster, String> + Send + Sync;

/// The pictures of documents, where packs have their serial.
const DOCUMENTS: u32 = u32::MAX;

/// Where the text of a drawing comes from.
#[derive(Debug, Clone)]
enum Source {
    Pack {
        pack: Arc<LoadedPack>,
        asset: PackAsset,
        variant: Variant,
    },
    Text(Arc<[u8]>),
}

impl Source {
    fn serial(&self) -> u32 {
        match self {
            Source::Pack { asset, .. } => asset.pack,
            Source::Text(_) => DOCUMENTS,
        }
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        match self {
            Source::Pack {
                pack,
                asset,
                variant,
            } => pack
                .file(*asset, *variant)
                .ok_or_else(|| "not in the pack".to_owned())
                .and_then(|file| file.read(&pack.folder)),
            Source::Text(text) => Ok(text.to_vec()),
        }
    }
}

#[derive(Debug, Clone)]
struct Request {
    source: Source,
    key: Key,
    /// The frame that last asked.
    frame: u64,
}

/// A drawing under way.
#[derive(Debug, Clone, Copy)]
struct Drawing {
    key: Key,
    pack: u32,
    since: Instant,
    worker: Worker,
    /// What the thread had worked before it.
    worked: Option<Duration>,
}

struct Kept {
    raster: Arc<Raster>,
    used: u64,
}

#[derive(Default)]
struct State {
    packs: Vec<Arc<LoadedPack>>,
    /// Counts changes of `packs`.
    generation: u64,
    frame: u64,
    new_in_frame: usize,
    pending: VecDeque<Request>,
    /// What the current thread draws, since when.
    drawing: Option<Drawing>,
    images: HashMap<Key, Kept>,
    bytes: usize,
    /// And why.
    failed: HashMap<Digest, String>,
    failed_order: VecDeque<Digest>,
    slow: HashSet<Digest>,
    /// Loads of packs set aside.
    degraded: HashSet<u32>,
    /// The thread that may take work and hand in results.
    thread: Option<u64>,
    threads_started: u64,
    /// A stuck thread was replaced once already.
    replaced: bool,
    /// The pack's folder, and what is wrong.
    problems: Vec<(PathBuf, String)>,
    notices: Vec<String>,
    closed: bool,
}

/// What the icons of contributed packs hold and do, for the metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IconImageStats {
    pub images: usize,
    pub image_bytes: usize,
    pub pending: usize,
    pub failed: usize,
    pub thread: bool,
}

/// The images, shared by the core, the thread and the frontend.
pub struct IconImages {
    state: Mutex<State>,
    work: Condvar,
    draw: Box<Draw>,
    waker: Arc<dyn Fn() + Send + Sync>,
    watchdog: Duration,
}

impl std::fmt::Debug for IconImages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconImages")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

fn draw(bytes: &[u8], side: u32) -> Result<Raster, String> {
    ide_svg::Icon::parse(bytes)
        .and_then(|icon| icon.draw(side))
        .map_err(|e| e.to_string())
}

impl IconImages {
    pub(crate) fn new(waker: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Self::with(waker, Box::new(draw), WATCHDOG)
    }

    fn with(waker: Arc<dyn Fn() + Send + Sync>, draw: Box<Draw>, watchdog: Duration) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::default(),
            work: Condvar::new(),
            draw,
            waker,
            watchdog,
        })
    }

    /// The state stays consistent between statements, so a panic elsewhere
    /// does not make it unusable.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The packs in use now. What belongs to others is dropped: images,
    /// waiting work, and the result of work that is under way.
    pub(crate) fn publish(&self, packs: Vec<Arc<LoadedPack>>) {
        let mut s = self.state();
        let same = s.packs.len() == packs.len()
            && s.packs
                .iter()
                .zip(&packs)
                .all(|(a, b)| a.serial == b.serial);
        if same {
            return;
        }
        s.generation += 1;
        s.pending.clear();
        s.images.clear();
        s.bytes = 0;
        s.failed.clear();
        s.failed_order.clear();
        s.slow.clear();
        s.problems.clear();
        s.degraded
            .retain(|d| *d == DOCUMENTS || packs.iter().any(|p| p.serial == *d));
        s.packs = packs;
        drop(s);
        // An idle thread ends when there is no pack left.
        self.work.notify_all();
    }

    /// Changes when the packs do: a frontend drops its copies then.
    pub fn generation(&self) -> u64 {
        self.state().generation
    }

    /// Once per painted frame, before the first [`Self::get`].
    pub fn begin_frame(&self) {
        let mut s = self.state();
        s.frame += 1;
        s.new_in_frame = 0;
    }

    /// `asset` at `side` pixels, or what to do until it is there. Never
    /// waits for the drawing.
    pub fn get(self: &Arc<Self>, asset: PackAsset, side: u32, variant: Variant) -> IconImage {
        let side = side.clamp(1, MAX_PIXELS);
        let mut s = self.state();
        self.check_stuck(&mut s, Instant::now());
        let Some(pack) = s.packs.iter().find(|p| p.serial == asset.pack).cloned() else {
            return IconImage::Failed;
        };
        let Some(file) = pack.file(asset, variant) else {
            return IconImage::Failed;
        };
        let key = (file.sha256, side);
        let source = Source::Pack {
            pack,
            asset,
            variant,
        };
        self.ask(s, key, source)
    }

    /// The same for the text of a picture in a document, by its digest.
    pub(crate) fn get_text(
        self: &Arc<Self>,
        digest: Digest,
        text: &Arc<[u8]>,
        side: u32,
    ) -> IconImage {
        let mut s = self.state();
        self.check_stuck(&mut s, Instant::now());
        let key = (digest, side.clamp(1, MAX_PIXELS));
        self.ask(s, key, Source::Text(Arc::clone(text)))
    }

    /// Why a text could not be drawn, when that is so.
    pub(crate) fn refused(&self, digest: &Digest) -> Option<String> {
        self.state().failed.get(digest).cloned()
    }

    /// Nothing shows pictures of documents any more: theirs go.
    pub(crate) fn drop_texts(&self) {
        let mut s = self.state();
        s.pending.retain(|r| !matches!(r.source, Source::Text(_)));
        if s.packs.is_empty() {
            s.images.clear();
            s.bytes = 0;
            s.failed.clear();
            s.failed_order.clear();
        }
    }

    fn ask(self: &Arc<Self>, mut s: MutexGuard<'_, State>, key: Key, source: Source) -> IconImage {
        let frame = s.frame;
        if let Some(kept) = s.images.get_mut(&key) {
            kept.used = frame;
            return IconImage::Ready(kept.raster.clone());
        }
        if s.degraded.contains(&source.serial()) || s.failed.contains_key(&key.0) {
            return IconImage::Failed;
        }
        if s.drawing.is_some_and(|d| d.key == key) {
            return IconImage::Pending;
        }
        if let Some(waiting) = s.pending.iter_mut().find(|r| r.key == key) {
            waiting.frame = frame;
            return IconImage::Pending;
        }
        if s.new_in_frame >= MAX_NEW_PER_FRAME {
            return IconImage::Pending;
        }
        if s.pending.len() >= MAX_PENDING {
            // Room for a visible row, at the cost of one that is gone.
            match s.pending.iter().position(|r| r.frame < frame) {
                Some(gone) => {
                    s.pending.remove(gone);
                }
                None => return IconImage::Pending,
            }
        }
        s.new_in_frame += 1;
        s.pending.push_back(Request { source, key, frame });
        self.start(&mut s);
        drop(s);
        self.work.notify_one();
        IconImage::Pending
    }

    /// Set a pack aside whose drawing does not end. Asked for by painting
    /// and by the core's turn; there is no timer of its own.
    pub(crate) fn tick(self: &Arc<Self>) {
        let mut s = self.state();
        if s.drawing.is_some() {
            self.check_stuck(&mut s, Instant::now());
        }
    }

    fn check_stuck(self: &Arc<Self>, s: &mut State, now: Instant) {
        let Some(drawing) = s.drawing else {
            return;
        };
        let passed = now.saturating_duration_since(drawing.since);
        if passed < self.watchdog {
            return;
        }
        let worked = drawing
            .worked
            .zip(drawing.worker.worked())
            .map(|(before, now)| now.saturating_sub(before));
        if worked.is_some_and(|w| w < self.watchdog) && passed < self.watchdog * WAITING {
            return;
        }
        let serial = drawing.pack;
        s.drawing = None;
        // It cannot be stopped; without the ticket its result is ignored.
        s.thread = None;
        s.degraded.insert(serial);
        s.pending.retain(|r| r.source.serial() != serial);
        s.notices.push(
            if serial == DOCUMENTS {
                "An SVG in a document takes too long to draw. Icon Preview draws none until Sorite starts again."
            } else {
                "An icon of the chosen icon pack takes too long to draw. Sorite's own icons are shown for that pack until Sorite starts again."
            }
            .to_owned(),
        );
        if std::mem::replace(&mut s.replaced, true) {
            // Twice: no contributed icons any more in this session.
            let all: Vec<u32> = s.packs.iter().map(|p| p.serial).collect();
            s.degraded.extend(all);
            s.degraded.insert(DOCUMENTS);
            s.pending.clear();
        } else if !s.pending.is_empty() {
            self.start(s);
        }
    }

    fn start(self: &Arc<Self>, s: &mut State) {
        if s.thread.is_some() || s.closed {
            return;
        }
        s.threads_started += 1;
        let ticket = s.threads_started;
        s.thread = Some(ticket);
        let images = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("icon-images".into())
            .spawn(move || images.run(ticket));
        if let Err(err) = started {
            log::warn!("no thread to draw icons: {err}");
            s.thread = None;
            s.pending.clear();
        }
    }

    /// The thread: one drawing at a time while its ticket is good.
    fn run(self: Arc<Self>, ticket: u64) {
        lower_priority();
        let worker = Worker::current();
        loop {
            let Some((request, generation)) = self.next(ticket, worker) else {
                return;
            };
            let clock = Clock::start();
            let result = request
                .source
                .read()
                .and_then(|bytes| (self.draw)(&bytes, request.key.1));
            let took = clock.elapsed();
            let mut s = self.state();
            if s.thread != Some(ticket) {
                return;
            }
            s.drawing = None;
            if s.generation == generation {
                s.finish(&request, result, took);
            }
            drop(s);
            (self.waker)();
        }
    }

    /// The next drawing, or `None` when this thread should end.
    fn next(&self, ticket: u64, worker: Worker) -> Option<(Request, u64)> {
        let mut s = self.state();
        loop {
            if s.thread != Some(ticket) {
                return None;
            }
            if s.closed || s.packs.is_empty() && s.pending.is_empty() {
                s.thread = None;
                return None;
            }
            if let Some(request) = s.pending.pop_front() {
                s.drawing = Some(Drawing {
                    key: request.key,
                    pack: request.source.serial(),
                    since: Instant::now(),
                    worker,
                    worked: worker.worked(),
                });
                return Some((request, s.generation));
            }
            let (guard, waited) = self
                .work
                .wait_timeout(s, IDLE)
                .unwrap_or_else(PoisonError::into_inner);
            s = guard;
            if waited.timed_out() && s.pending.is_empty() {
                if s.thread == Some(ticket) {
                    s.thread = None;
                }
                return None;
            }
        }
    }

    /// Files that could not be drawn, and why.
    pub fn problems(&self) -> Vec<String> {
        let state = self.state();
        state
            .problems
            .iter()
            .map(|(_, text)| text.clone())
            .collect()
    }

    /// The problems of the packs in one extension's folder.
    pub fn problems_in(&self, folder: &Path) -> Vec<String> {
        let state = self.state();
        state
            .problems
            .iter()
            .filter(|(of, _)| of == folder)
            .map(|(_, text)| text.clone())
            .collect()
    }

    pub(crate) fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.state().notices)
    }

    pub fn stats(&self) -> IconImageStats {
        let s = self.state();
        IconImageStats {
            images: s.images.len(),
            image_bytes: s.bytes,
            pending: s.pending.len(),
            failed: s.failed.len(),
            thread: s.thread.is_some(),
        }
    }

    /// The session ends: the thread does too, at the latest after the
    /// drawing it is in.
    pub(crate) fn close(&self) {
        let mut s = self.state();
        s.closed = true;
        s.pending.clear();
        drop(s);
        self.work.notify_all();
    }
}

impl State {
    fn finish(&mut self, request: &Request, result: Result<Raster, String>, took: Duration) {
        let (digest, _) = request.key;
        match result {
            Ok(raster) => {
                // Twice, so that one pause of a busy machine does not
                // cost an icon.
                if took > SLOW && !self.slow.insert(digest) {
                    self.fail(request, "takes too long to draw");
                }
                self.keep(request.key, raster);
            }
            Err(why) => self.fail(request, &why),
        }
    }

    fn keep(&mut self, key: Key, raster: Raster) {
        self.bytes += raster.rgba.len();
        self.images.insert(
            key,
            Kept {
                raster: Arc::new(raster),
                used: self.frame,
            },
        );
        while self.bytes > MAX_IMAGE_BYTES {
            let Some(oldest) = self
                .images
                .iter()
                .min_by_key(|(_, k)| k.used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some(gone) = self.images.remove(&oldest) {
                self.bytes -= gone.raster.rgba.len();
            }
        }
    }

    fn fail(&mut self, request: &Request, why: &str) {
        let digest = request.key.0;
        if self.failed.insert(digest, why.to_owned()).is_some() {
            return;
        }
        self.failed_order.push_back(digest);
        if self.failed_order.len() > MAX_FAILED
            && let Some(oldest) = self.failed_order.pop_front()
        {
            self.failed.remove(&oldest);
        }
        if self.problems.len() < MAX_PROBLEMS
            && let Source::Pack {
                pack,
                asset,
                variant,
            } = &request.source
            && let Some(file) = pack.file(*asset, *variant)
        {
            // The reason may name the file already.
            let text = if why.contains(&*file.path) {
                why.to_owned()
            } else {
                format!("{}: {why}", file.path)
            };
            self.problems.push((pack.folder.clone(), text));
        }
    }
}

/// How long the thread worked. Its own processor time where the system
/// tells it, so waiting for others does not count; else the time that
/// passed.
struct Clock {
    #[cfg(unix)]
    start: rustix::time::Timespec,
    #[cfg(not(unix))]
    start: Instant,
}

impl Clock {
    #[cfg(unix)]
    fn start() -> Self {
        Self {
            start: rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime),
        }
    }

    #[cfg(unix)]
    fn elapsed(&self) -> Duration {
        let nanos = |t: rustix::time::Timespec| {
            i128::from(t.tv_sec) * 1_000_000_000 + i128::from(t.tv_nsec)
        };
        let now = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        Duration::from_nanos(u64::try_from(nanos(now) - nanos(self.start)).unwrap_or(0))
    }

    #[cfg(not(unix))]
    fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    #[cfg(not(unix))]
    fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }
}

/// The drawing thread, as the system knows it.
#[derive(Debug, Clone, Copy)]
struct Worker {
    #[cfg(target_os = "linux")]
    id: i32,
}

impl Worker {
    fn current() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            id: rustix::thread::gettid().as_raw_nonzero().get(),
        }
    }

    /// The processor time it has used, asked from another thread. `None`
    /// where only the time that passed is known.
    #[cfg(target_os = "linux")]
    fn worked(self) -> Option<Duration> {
        let text =
            std::fs::read_to_string(format!("/proc/self/task/{}/schedstat", self.id)).ok()?;
        let nanos = text.split(' ').next()?.parse().ok()?;
        Some(Duration::from_nanos(nanos))
    }

    #[cfg(not(target_os = "linux"))]
    #[expect(clippy::unused_self, reason = "Linux asks for the thread")]
    fn worked(self) -> Option<Duration> {
        None
    }
}

/// Behind everything else, where a thread can say so without unsafe code.
/// On Linux the "process" priority of a thread id is that thread's own.
/// Elsewhere that call would change the whole process.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    if let Err(err) = rustix::process::setpriority_process(Some(rustix::thread::gettid()), 19) {
        log::debug!("icon thread keeps its priority: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_packs::test_pack;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn images(draw: Box<Draw>, watchdog: Duration) -> Arc<IconImages> {
        IconImages::with(Arc::new(|| {}), draw, watchdog)
    }

    fn blank() -> Box<Draw> {
        Box::new(|_, side| {
            Ok(Raster {
                side,
                rgba: vec![0; (side * side * 4) as usize],
            })
        })
    }

    fn asset(pack: u32, asset: u16) -> PackAsset {
        PackAsset { pack, asset }
    }

    /// Ask until it is not pending.
    fn settled(images: &Arc<IconImages>, a: PackAsset, side: u32) -> IconImage {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            images.begin_frame();
            match images.get(a, side, Variant::Dark) {
                IconImage::Pending => {}
                done => return done,
            }
            assert!(Instant::now() < deadline, "{images:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn no_pack_no_thread_and_an_old_handle_finds_nothing() {
        let i = images(blank(), WATCHDOG);
        assert!(matches!(
            i.get(asset(1, 0), 16, Variant::Dark),
            IconImage::Failed
        ));
        assert_eq!(i.stats(), IconImageStats::default());
        let dir = tempfile::tempdir().unwrap();
        i.publish(vec![test_pack(dir.path(), 2, 3)]);
        assert!(!i.stats().thread);
        assert!(matches!(
            i.get(asset(1, 0), 16, Variant::Dark),
            IconImage::Failed
        ));
        assert!(matches!(
            i.get(asset(2, 3), 16, Variant::Dark),
            IconImage::Failed
        ));
        assert!(matches!(settled(&i, asset(2, 0), 16), IconImage::Ready(r) if r.side == 16));
        // Gone with the pack, and so is the thread.
        i.publish(Vec::new());
        let deadline = Instant::now() + Duration::from_secs(20);
        while i.stats() != IconImageStats::default() {
            assert!(Instant::now() < deadline, "{i:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_queue_and_the_images_stay_within_their_bounds() {
        let dir = tempfile::tempdir().unwrap();
        // Nothing is drawn until the gate opens.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let held = Arc::clone(&gate);
        let i = images(
            Box::new(move |_, side| {
                let mut open = held.0.lock().unwrap();
                while !*open {
                    open = held.1.wait(open).unwrap();
                }
                Ok(Raster {
                    side,
                    rgba: vec![0; (side * side * 4) as usize],
                })
            }),
            Duration::from_secs(3600),
        );
        i.publish(vec![test_pack(dir.path(), 1, 200)]);
        for frame in 0..4 {
            i.begin_frame();
            for n in frame * 40..(frame + 1) * 40 {
                assert!(matches!(
                    i.get(asset(1, n), 128, Variant::Dark),
                    IconImage::Pending
                ));
            }
            // One may be with the thread already.
            assert!(i.stats().pending <= MAX_PENDING.min((usize::from(frame) + 1) * 32));
        }
        // The newest rows took the places of those that are gone.
        let waiting: Vec<u16> = (i.state().pending.iter())
            .filter_map(|r| match &r.source {
                Source::Pack { asset, .. } => Some(asset.asset),
                Source::Text(_) => None,
            })
            .collect();
        assert!(
            waiting.contains(&120) && waiting.contains(&151),
            "{waiting:?}"
        );
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        for n in 0..200 {
            assert!(matches!(settled(&i, asset(1, n), 128), IconImage::Ready(_)));
            assert!(i.stats().image_bytes <= MAX_IMAGE_BYTES);
        }
        assert_eq!(i.stats().images, MAX_IMAGE_BYTES / (128 * 128 * 4));
        i.close();
    }

    #[test]
    fn a_result_for_an_earlier_pack_is_thrown_away() {
        let dir = tempfile::tempdir().unwrap();
        let (started_tx, started) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (started_tx, wait) = (Mutex::new(started_tx), Mutex::new(wait));
        let i = images(
            Box::new(move |_, side| {
                started_tx.lock().unwrap().send(()).unwrap();
                let _ = wait.lock().unwrap().recv();
                Ok(Raster {
                    side,
                    rgba: vec![0; (side * side * 4) as usize],
                })
            }),
            Duration::from_secs(3600),
        );
        i.publish(vec![test_pack(dir.path(), 1, 1)]);
        i.get(asset(1, 0), 16, Variant::Dark);
        started.recv().unwrap();
        let before = i.generation();
        i.publish(vec![test_pack(dir.path(), 2, 1)]);
        assert_ne!(i.generation(), before);
        i.get(asset(2, 0), 32, Variant::Dark);
        go.send(()).unwrap();
        // The second drawing starts after the first was handed in.
        started.recv().unwrap();
        assert_eq!(i.stats().images, 0);
        drop(go);
        assert!(matches!(settled(&i, asset(2, 0), 32), IconImage::Ready(_)));
        assert_eq!(i.stats().images, 1);
        i.close();
    }

    #[test]
    fn a_drawing_that_does_not_end_costs_its_pack_not_the_others() {
        // Longer than anything here waits.
        const LONG: Duration = Duration::from_secs(25);
        let dir = tempfile::tempdir().unwrap();
        // Packs 1 and 3 do not come back before the test ends; the files of
        // pack 2 are drawn.
        let over = Arc::new(AtomicBool::new(false));
        let end = Arc::clone(&over);
        let i = images(
            Box::new(move |bytes, side| {
                if bytes.starts_with(b"1:") || bytes.starts_with(b"3:") {
                    while !end.load(Ordering::Relaxed) {
                        std::hint::spin_loop();
                    }
                }
                Ok(Raster {
                    side,
                    rgba: vec![0; (side * side * 4) as usize],
                })
            }),
            LONG,
        );
        // Nothing else can look stuck, however slow this machine is: the
        // test says when too much time has passed for the drawing of `pack`.
        let too_long = |pack: u32| {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(d) = i.state().drawing.as_mut().filter(|d| d.pack == pack) {
                    d.since = d.since.checked_sub(LONG * WAITING).unwrap();
                    return;
                }
                assert!(Instant::now() < deadline, "{i:?}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let packs = || {
            [1, 2, 3]
                .map(|n| test_pack(&dir.path().join(n.to_string()), n, 2))
                .to_vec()
        };
        i.publish(packs());
        i.get(asset(1, 0), 16, Variant::Dark);
        too_long(1);
        assert!(matches!(settled(&i, asset(1, 0), 16), IconImage::Failed));
        assert_eq!(i.take_notices().len(), 1);
        // Its other icons are not tried either; another pack goes on, on a
        // second thread.
        assert!(matches!(settled(&i, asset(1, 1), 16), IconImage::Failed));
        assert!(matches!(settled(&i, asset(2, 0), 16), IconImage::Ready(_)));
        assert_eq!(i.state().threads_started, 2);
        // The second time there is no third thread, and what was drawn
        // stays.
        i.get(asset(3, 0), 16, Variant::Dark);
        too_long(3);
        assert!(matches!(settled(&i, asset(3, 0), 16), IconImage::Failed));
        assert_eq!(i.take_notices().len(), 1);
        assert!(matches!(settled(&i, asset(2, 1), 16), IconImage::Failed));
        assert!(matches!(settled(&i, asset(2, 0), 16), IconImage::Ready(_)));
        assert_eq!(i.state().threads_started, 2);
        over.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_file_that_cannot_be_drawn_is_tried_once() {
        let dir = tempfile::tempdir().unwrap();
        let drawn = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&drawn);
        let i = images(
            Box::new(move |_, _| {
                count.fetch_add(1, Ordering::SeqCst);
                Err("not an icon".into())
            }),
            WATCHDOG,
        );
        i.publish(vec![test_pack(dir.path(), 1, 2)]);
        for side in [16, 16, 32] {
            assert!(matches!(settled(&i, asset(1, 0), side), IconImage::Failed));
        }
        assert_eq!(drawn.load(Ordering::SeqCst), 1);
        assert_eq!(i.problems(), ["0.svg: not an icon"]);
        // Changed since the pack was read: not drawn at all.
        std::fs::write(dir.path().join("1.svg"), "other").unwrap();
        assert!(matches!(settled(&i, asset(1, 1), 16), IconImage::Failed));
        assert_eq!(drawn.load(Ordering::SeqCst), 1);
        assert!(i.problems()[1].contains("not the file the pack was made with"));
        i.close();
    }
}
