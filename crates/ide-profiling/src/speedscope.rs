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
        // memray's memory profiles (P4-025).
        "bytes" => (Unit::Bytes, None),
        other => {
            return err(format!(
                "unit `{other}` is not a time, a sample count or bytes"
            ));
        }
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

/// Most profiles (threads) of one file read; more are counted as dropped.
const MAX_PROFILES: usize = 256;

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let file: File =
        serde_json::from_str(text).map_err(|e| ReadError(format!("not a speedscope file: {e}")))?;
    let unit_of = |p: &RawProfile| match p {
        RawProfile::Sampled { unit, .. } | RawProfile::Evented { unit, .. } => unit.clone(),
    };
    let Some(first) = file.profiles.first() else {
        return err("the file has no profiles");
    };
    let unit_name = unit_of(first);
    let (u, scale) = unit(&unit_name)?;
    let mut b = Builder::new(Format::Speedscope, u);
    let mut ids = Vec::with_capacity(file.shared.frames.len());
    for f in &file.shared.frames {
        ids.push(b.frame(Frame::new(&f.name, f.file.as_deref(), f.line)));
    }
    // One profile per thread (dotnet-trace writes one for each): all are
    // read, each under a frame naming it when there are several. Profiles
    // counting another unit than the first (memray writes allocation
    // counts beside bytes) measure something else and are left out.
    let profiles: Vec<RawProfile> = file
        .profiles
        .into_iter()
        .filter(|p| unit_of(p) == unit_name)
        .collect();
    let several = profiles.len() > 1;
    let total = profiles.len();
    let mut name = None;
    for (n, profile) in profiles.into_iter().enumerate() {
        if n >= MAX_PROFILES {
            b.dropped((total - MAX_PROFILES) as u64);
            break;
        }
        let label = match &profile {
            RawProfile::Sampled { name, .. } | RawProfile::Evented { name, .. } => {
                name.clone().unwrap_or_else(|| format!("profile {}", n + 1))
            }
        };
        let prefix = if several {
            b.frame(Frame::new(&label, None, None))
        } else {
            None
        };
        let before = b.total();
        let own = add_profile(&mut b, &ids, profile, prefix, scale)?;
        if several {
            let weight = b.total() - before;
            b.thread(&label, weight);
        }
        if n == 0 {
            name = own;
        }
    }
    let name = if several {
        file.name.or(name)
    } else {
        name.or(file.name)
    };
    Ok(b.finish(name, None))
}

/// Add one profile's stacks, under `prefix` when given; returns its name.
fn add_profile(
    b: &mut Builder,
    ids: &[Option<u32>],
    profile: RawProfile,
    prefix: Option<u32>,
    scale: Option<f64>,
) -> Result<Option<String>, ReadError> {
    let id = |i: usize| -> Result<Option<u32>, ReadError> {
        ids.get(i)
            .copied()
            .ok_or_else(|| ReadError(format!("frame {i} does not exist")))
    };
    let base: Vec<u32> = prefix.into_iter().collect();
    let name;
    match profile {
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
                stack.extend_from_slice(&base);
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
            let mut open: Vec<u32> = base.clone();
            let mut last = start_value;
            for e in &events {
                if e.at < last {
                    return err("events are not in time order");
                }
                if open.len() > base.len() {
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
                        if open.len() <= base.len() || open.pop() != f {
                            return err("a close event does not match the open frame");
                        }
                    }
                    other => return err(format!("event type `{other}` is not O or C")),
                }
            }
            if open.len() > base.len() {
                return err("frames are still open at the end");
            }
        }
    }
    Ok(name)
}
