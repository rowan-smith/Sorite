//! speedscope JSON: shared frames, then profiles that are either
//! "sampled" (stacks of frame indexes with weights) or "evented" (open and
//! close events). The first profile is read; the file's name is kept.
//! Written by dotnet-trace (`--format speedscope`), py-spy, rbspy and
//! converters.

use serde::Deserialize;

use crate::{Builder, Format, Frame, MAX_DEPTH, Profile, ReadError, Unit, err};

#[derive(Deserialize)]
struct File {
    shared: Shared,
    profiles: Vec<RawProfile>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Shared {
    frames: Vec<RawFrame>,
}

#[derive(Deserialize)]
struct RawFrame {
    name: String,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    line: Option<u32>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum RawProfile {
    #[serde(rename = "sampled")]
    Sampled {
        #[serde(default)]
        name: Option<String>,
        unit: String,
        samples: Vec<Vec<usize>>,
        weights: Vec<f64>,
    },
    #[serde(rename = "evented")]
    Evented {
        #[serde(default)]
        name: Option<String>,
        unit: String,
        #[serde(rename = "startValue")]
        start_value: f64,
        #[serde(rename = "endValue")]
        end_value: f64,
        events: Vec<Event>,
    },
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    frame: usize,
    at: f64,
}

/// (unit, nanoseconds per unit); `None` for "none" (sample counts).
fn unit(name: &str) -> Result<(Unit, Option<f64>), ReadError> {
    Ok(match name {
        "none" => (Unit::Samples, None),
        "nanoseconds" => (Unit::Nanoseconds, Some(1.0)),
        "microseconds" => (Unit::Nanoseconds, Some(1e3)),
        "milliseconds" => (Unit::Nanoseconds, Some(1e6)),
        "seconds" => (Unit::Nanoseconds, Some(1e9)),
        other => return err(format!("unit `{other}` is not a time or sample count")),
    })
}

fn weight(v: f64, scale: Option<f64>) -> u64 {
    let w = v * scale.unwrap_or(1.0);
    if w.is_finite() && w > 0.0 {
        w.round() as u64
    } else {
        0
    }
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let file: File =
        serde_json::from_str(text).map_err(|e| ReadError(format!("not a speedscope file: {e}")))?;
    let Some(first) = file.profiles.into_iter().next() else {
        return err("the file has no profiles");
    };
    let unit_name = match &first {
        RawProfile::Sampled { unit, .. } | RawProfile::Evented { unit, .. } => unit.clone(),
    };
    let (u, scale) = unit(&unit_name)?;
    let mut b = Builder::new(Format::Speedscope, u);
    let mut ids = Vec::with_capacity(file.shared.frames.len());
    for f in &file.shared.frames {
        ids.push(b.frame(Frame::new(&f.name, f.file.as_deref(), f.line)));
    }
    let id = |i: usize| -> Result<Option<u32>, ReadError> {
        ids.get(i)
            .copied()
            .ok_or_else(|| ReadError(format!("frame {i} does not exist")))
    };
    let name;
    match first {
        RawProfile::Sampled {
            name: n,
            samples,
            weights,
            ..
        } => {
            name = n;
            if samples.len() != weights.len() {
                return err("samples and weights differ in length");
            }
            let mut stack = Vec::new();
            for (s, w) in samples.iter().zip(&weights) {
                stack.clear();
                let mut cut = false;
                for f in s {
                    match id(*f)? {
                        Some(i) => stack.push(i),
                        None => cut = true,
                    }
                }
                if cut {
                    b.dropped(1);
                }
                b.add(&stack, weight(*w, scale))?;
            }
        }
        RawProfile::Evented {
            name: n,
            start_value,
            end_value,
            events,
            ..
        } => {
            name = n;
            if end_value < start_value {
                return err("the profile ends before it starts");
            }
            // Between events, the open stack accrues the elapsed time.
            let mut open: Vec<u32> = Vec::new();
            let mut last = start_value;
            for e in &events {
                if e.at < last {
                    return err("events are not in time order");
                }
                if !open.is_empty() {
                    b.add(&open, weight(e.at - last, scale))?;
                }
                last = e.at;
                let f = id(e.frame)?;
                match e.kind.as_str() {
                    "O" => {
                        if open.len() >= MAX_DEPTH {
                            return err("the stack is deeper than the bound");
                        }
                        match f {
                            Some(i) => open.push(i),
                            None => return err("more frames than the bound"),
                        }
                    }
                    "C" => {
                        if open.pop() != f {
                            return err("a close event does not match the open frame");
                        }
                    }
                    other => return err(format!("event type `{other}` is not O or C")),
                }
            }
            if !open.is_empty() {
                return err("frames are still open at the end");
            }
        }
    }
    Ok(b.finish(name.or(file.name), None))
}
