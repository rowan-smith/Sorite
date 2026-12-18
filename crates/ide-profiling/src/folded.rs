//! Folded stacks: one line per stack, frames joined by `;` outermost
//! first, then a space and a count (`main;parse;lex 42`). Written by
//! `stackcollapse-*`, `inferno-collapse-*`, py-spy, async-profiler.
//! A frame may end with an annotation such as `_[k]` (kernel) or
//! `_[j]` (JIT), kept as part of the name. Frames carry no location.

use crate::{Builder, Format, Frame, Profile, ReadError, Unit, err};

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let mut b = Builder::new(Format::Folded, Unit::Samples);
    let mut lines = 0usize;
    let mut bad = 0u64;
    let mut stack: Vec<u32> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        lines += 1;
        let Some((frames, count)) = line.rsplit_once(' ') else {
            bad += 1;
            continue;
        };
        let Ok(count) = count.parse::<u64>() else {
            bad += 1;
            continue;
        };
        stack.clear();
        let mut cut = false;
        for name in frames.split(';') {
            match b.frame(Frame::new(name, None, None)) {
                Some(id) => stack.push(id),
                None => {
                    cut = true;
                    break;
                }
            }
        }
        if cut {
            b.dropped(1);
        }
        b.add(&stack, count)?;
    }
    if lines == 0 {
        return err("no stacks: the file is empty or is not a profile");
    }
    if bad as usize == lines {
        return err("no line has the folded-stack form `frame;frame count`");
    }
    b.dropped(bad);
    Ok(b.finish(None, None))
}
