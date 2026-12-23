//! Linux `perf` samples as `perf script` prints them (Phase 3 033), with
//! the fields `comm,tid,ip,sym,srcline`:
//!
//! ```text
//! hot   16715
//!         55dd444854c1 _RNvCsb1lSXxzcOsa_3hot4spin
//!   /work/hot/src/main.rs:5
//!         55dd44485446 _RNvCsb1lSXxzcOsa_3hot4main
//!   /work/hot/src/main.rs:14
//! ```
//!
//! One sample per block, innermost frame first; each frame may be
//! followed by its source line (`??:0` when unknown, `(inlined)` for an
//! inlined call). Rust symbols, which perf may print mangled, are
//! demangled here; perf demangles C++ itself.

use crate::{Builder, Format, Frame, Profile, ReadError, Unit, err};

/// Whether `text` looks like `perf script` output: a header line, then
/// an indented line starting with a hexadecimal address.
pub(crate) fn detect(text: &str) -> bool {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let (Some(header), Some(first)) = (lines.next(), lines.next()) else {
        return false;
    };
    !header.starts_with(char::is_whitespace)
        && first.starts_with(char::is_whitespace)
        && first
            .split_whitespace()
            .next()
            .is_some_and(|a| a.len() >= 4 && a.chars().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let mut b = Builder::new(Format::PerfScript, Unit::Samples);
    let mut samples = 0u64;
    // Innermost first while collected.
    let mut frames: Vec<(String, Option<(String, u32)>)> = Vec::new();
    let mut in_sample = false;
    let mut stack = Vec::new();
    // The sample's thread, from its header (`comm tid`).
    let mut thread = String::new();
    let mut flush = |frames: &mut Vec<(String, Option<(String, u32)>)>,
                     b: &mut Builder,
                     samples: &mut u64,
                     thread: &str|
     -> Result<(), ReadError> {
        if frames.is_empty() {
            return Ok(());
        }
        *samples += 1;
        if !thread.is_empty() {
            b.thread(thread, 1);
        }
        stack.clear();
        let mut cut = false;
        for (name, place) in frames.iter().rev() {
            let (file, line) = match place {
                Some((f, l)) => (Some(f.as_str()), Some(*l)),
                None => (None, None),
            };
            match b.frame(Frame::new(name, file, line)) {
                Some(id) => stack.push(id),
                None => cut = true,
            }
        }
        if cut {
            b.dropped(1);
        }
        frames.clear();
        b.add(&stack, 1)
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut frames, &mut b, &mut samples, &thread)?;
            in_sample = false;
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            // A header: a new sample (a missing blank line is tolerated).
            flush(&mut frames, &mut b, &mut samples, &thread)?;
            thread = thread_of(line);
            in_sample = true;
            continue;
        }
        if !in_sample {
            return err("perf script output: a frame line came before any sample header");
        }
        let trimmed = line.trim();
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("");
        if first.chars().all(|c| c.is_ascii_hexdigit()) && !first.is_empty() {
            let symbol = parts.next().unwrap_or("").trim();
            frames.push((symbol_name(symbol), None));
        } else if let Some(last) = frames.last_mut() {
            last.1 = source_line(trimmed);
        }
    }
    flush(&mut frames, &mut b, &mut samples, &thread)?;
    if samples == 0 {
        return err("perf recorded no samples (was the program too short-lived?)");
    }
    Ok(b.finish(None, None))
}

/// `hot   16715` → `hot (16715)`; a header without a thread id is used
/// as written.
fn thread_of(header: &str) -> String {
    let mut parts = header.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some(comm), Some(tid)) if tid.chars().all(|c| c.is_ascii_digit()) => {
            format!("{comm} ({tid})")
        }
        _ => header.trim().to_owned(),
    }
}

/// `sym+0x1a (dso)` or `sym`: the symbol, demangled when it is a Rust one;
/// `[unknown]` stays unknown.
fn symbol_name(text: &str) -> String {
    let text = text.split(" (").next().unwrap_or(text).trim();
    let text = match text.rsplit_once("+0x") {
        Some((name, offset)) if offset.chars().all(|c| c.is_ascii_hexdigit()) => name,
        _ => text,
    };
    let text = text.split("@@").next().unwrap_or(text);
    if (text.starts_with("_R") || text.starts_with("_ZN"))
        && let Ok(d) = rustc_demangle::try_demangle(text)
    {
        // `{:#}` leaves out the hash suffix.
        return format!("{d:#}");
    }
    text.to_owned()
}

/// `path:line` or `path:line (inlined)`; `??:0` and lines of 0 are
/// unknown.
fn source_line(text: &str) -> Option<(String, u32)> {
    let text = text.strip_suffix("(inlined)").unwrap_or(text).trim();
    let (path, line) = text.rsplit_once(':')?;
    let line: u32 = line.trim().parse().ok().filter(|&l| l > 0)?;
    if path.is_empty() || path.starts_with("??") {
        return None;
    }
    Some((path.to_owned(), line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_lose_offsets_versions_and_rust_mangling() {
        assert_eq!(symbol_name("_RNvCsb1lSXxzcOsa_3hot4spin"), "hot::spin");
        assert_eq!(
            symbol_name("_ZN3hot4spin17h0123456789abcdefE+0x1a (/w/hot)"),
            "hot::spin"
        );
        assert_eq!(
            symbol_name("__libc_start_main@@GLIBC_2.34"),
            "__libc_start_main"
        );
        assert_eq!(symbol_name("spin(unsigned long)"), "spin(unsigned long)");
        assert_eq!(symbol_name("[unknown]"), "[unknown]");
        assert_eq!(
            source_line("/w/src/main.rs:5"),
            Some(("/w/src/main.rs".into(), 5))
        );
        assert_eq!(
            source_line("/w/a.rs:7 (inlined)"),
            Some(("/w/a.rs".into(), 7))
        );
        assert_eq!(source_line("??:0"), None);
        assert_eq!(source_line("libc-start.c:0"), None);
    }
}
