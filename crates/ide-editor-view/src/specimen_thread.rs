//! Draws with a font file away from the frame: one thread for each font in
//! sight, which ends with it. What is wanted now replaces what was wanted
//! before, so a slider that moves leaves no queue behind, and a font that
//! breaks the text engine or keeps it busy costs its own picture only.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::fonts::FontFile;
use crate::specimen::{Drawn, Setting, Specimen};

/// A drawing that takes longer is given up.
pub const LONGEST: Duration = Duration::from_secs(10);

/// Something to draw.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Text {
        text: Arc<str>,
        setting: Setting,
    },
    /// Characters beside each other, each in the middle of a cell of so many
    /// pixels.
    Cells {
        characters: Arc<[char]>,
        cell: [u32; 2],
        setting: Setting,
    },
}

#[derive(Default)]
struct State {
    todo: VecDeque<Job>,
    doing: Option<(Job, Instant)>,
    done: Vec<(Job, Drawn)>,
    broken: Option<String>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The thread that draws with one font.
pub struct Painter {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Painter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painter").finish_non_exhaustive()
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.closed = true;
        state.todo.clear();
        self.shared.wake.notify_one();
    }
}

impl Painter {
    /// `ready` is called on the thread after each drawing.
    pub fn new(file: FontFile, ready: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let on = Arc::clone(&shared);
        let started = std::thread::Builder::new()
            .name("sorite-specimen".into())
            .spawn(move || {
                let run = || run(&on, file, &ready);
                if let Err(why) = catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
                    Err("The text engine cannot draw with this font: it is damaged.".into())
                }) {
                    on.state().broken = Some(why);
                }
                ready();
            });
        if let Err(err) = started {
            shared.state().broken = Some(format!("No thread to draw the font with: {err}"));
        }
        Self { shared }
    }

    /// Draw these and nothing else, the first one first.
    pub fn want(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut state = self.shared.state();
        let doing = state.doing.take();
        state.todo = jobs
            .into_iter()
            .filter(|j| doing.as_ref().is_none_or(|(d, _)| d != j))
            .collect();
        state.doing = doing;
        self.shared.wake.notify_one();
    }

    /// What was drawn since the last call.
    pub fn take(&self) -> Vec<(Job, Drawn)> {
        std::mem::take(&mut self.shared.state().done)
    }

    /// Why nothing more comes, in words.
    pub fn broken(&self) -> Option<String> {
        let state = self.shared.state();
        let long = state
            .doing
            .as_ref()
            .is_some_and(|(_, s)| s.elapsed() > LONGEST);
        state.broken.clone().or_else(|| {
            long.then(|| "Drawing with this font takes too long, so it was given up.".into())
        })
    }

    /// Whether a drawing is under way.
    pub fn busy(&self) -> bool {
        let state = self.shared.state();
        state.doing.is_some() || !state.todo.is_empty()
    }
}

fn run(shared: &Shared, file: FontFile, ready: &dyn Fn()) -> Result<(), String> {
    let mut specimen =
        Specimen::new(file).ok_or("The text engine finds no font that it can draw in it.")?;
    loop {
        let job = {
            let mut state = shared.state();
            loop {
                if state.closed {
                    return Ok(());
                }
                if let Some(job) = state.todo.pop_front() {
                    state.doing = Some((job.clone(), Instant::now()));
                    break job;
                }
                state = (shared.wake.wait(state)).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let drawn = match &job {
            Job::Text { text, setting } => specimen.draw(text, setting),
            Job::Cells {
                characters,
                cell,
                setting,
            } => cells(&mut specimen, characters, *cell, setting),
        };
        let mut state = shared.state();
        state.doing = None;
        state.done.push((job, drawn));
        drop(state);
        ready();
    }
}

/// Each character in its cell. What is larger than the cell is cut.
fn cells(specimen: &mut Specimen, characters: &[char], cell: [u32; 2], setting: &Setting) -> Drawn {
    let [wide, high] = cell.map(|c| c.clamp(1, 512) as usize);
    let characters = &characters[..characters.len().min(64)];
    let width = wide * characters.len();
    let mut out = Drawn {
        width: width as u32,
        height: high as u32,
        rgba: vec![0; width * high * 4],
        ..Drawn::default()
    };
    for (i, c) in characters.iter().enumerate() {
        let one = specimen.draw(c.encode_utf8(&mut [0; 4]), setting);
        out.glyphs += one.glyphs;
        out.missing += one.missing;
        let (w, h) = (one.width as usize, one.height as usize);
        // The middle of the drawing on the middle of the cell.
        let (from_x, to_x) = (w.saturating_sub(wide) / 2, wide.saturating_sub(w) / 2);
        let (from_y, to_y) = (h.saturating_sub(high) / 2, high.saturating_sub(h) / 2);
        let bytes = w.min(wide) * 4;
        for y in 0..h.min(high) {
            let from = ((from_y + y) * w + from_x) * 4;
            let to = ((to_y + y) * width + i * wide + to_x) * 4;
            out.rgba[to..to + bytes].copy_from_slice(&one.rgba[from..from + bytes]);
        }
    }
    out
}
