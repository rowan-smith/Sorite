//! What a crash report needs besides its stack trace.
//!
//! The distributed program holds no function names (P4H-012), so its traces
//! are addresses. This says which build they are from and where the program
//! was loaded; `tools/packaging/release_build.py trace` turns them into
//! functions and lines with that build's symbol file.

use std::fmt::Write as _;

/// A function whose address tells where the program was loaded.
#[inline(never)]
fn trace_point() -> usize {
    std::hint::black_box(0)
}

/// `Sorite 0.1.0 · … (linux x86_64). Trace point 0x55c335ed0b70`.
fn build_line() -> String {
    let info = ide_core::startup::build_info();
    trace_point();
    format!(
        "Sorite {} ({} {}). Trace point {:#x}",
        info.summary(),
        info.os,
        info.arch,
        trace_point as fn() -> usize as usize
    )
}

/// The addresses in a full stack trace, each after a space. A frame of
/// functions built into each other is listed once.
fn calls(trace: &str) -> String {
    let mut found: Vec<&str> = trace
        .lines()
        .filter_map(|line| line.trim_start().split_once(": "))
        .filter(|(number, _)| number.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|(_, frame)| frame.split_whitespace().next())
        .filter(|address| address.starts_with("0x") && *address != "0x0")
        .collect();
    found.dedup();
    found.iter().map(|address| format!(" {address}")).collect()
}

/// Windowing libraries load some system libraries at runtime and panic if
/// they are missing. An actionable hint for those panics.
fn hint(message: &str) -> Option<&'static str> {
    ["xkbcommon", "libX11", "EGL", "libGL"]
        .iter()
        .any(|library| message.contains(library))
        .then_some(
            "sorite: a system graphics library is missing. On Debian/Ubuntu install \
             libxkbcommon-x11-0 libx11-6 libgl1 (see the Getting started documentation).",
        )
}

/// Say after every panic which build it was, where it happened, and what may
/// help. The standard message leaves calls without names out.
pub(crate) fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Nothing went wrong in Sorite: no trace, and what to do comes first.
        if let Some(hint) = hint(&info.to_string()) {
            eprintln!("{hint}\n({})", reason(info));
            return;
        }
        default(info);
        let mut more = build_line();
        if !cfg!(debug_assertions) {
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = write!(more, "\nCalls:{}", calls(&format!("{trace:#}")));
        }
        eprintln!("{more}");
    }));
}

/// The first line of what a panic says, without its place in the source.
fn reason(info: &std::panic::PanicHookInfo<'_>) -> String {
    let text = info.payload_as_str().unwrap_or("no reason was given");
    text.lines().next().unwrap_or_default().to_owned()
}

/// `--check-crash-trace`: fail on purpose, two calls deep, so that a build
/// can be checked for readable traces.
#[inline(never)]
pub(crate) fn fail_on_purpose() {
    failing_step(std::hint::black_box(3));
}

#[inline(never)]
fn failing_step(step: u32) {
    assert!(step == 0, "a failure on purpose, to check the trace");
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_crash_names_the_build_and_where_it_was_loaded() {
        let line = super::build_line();
        assert!(line.starts_with("Sorite 0."), "{line}");
        let (_, address) = line.split_once("Trace point 0x").expect("the address");
        assert!(
            u64::from_str_radix(address, 16).is_ok_and(|a| a > 0),
            "{line}"
        );
    }

    #[test]
    fn the_calls_are_the_addresses_of_the_frames_only() {
        let trace = "   0:     0x55c335eeb56b - <unknown>\n  14:     0x7f9480e2a1ca - __libc_start\n             at ./csu/libc.c:58:16\n  17:                0x0 - <unknown>\n";
        assert_eq!(super::calls(trace), " 0x55c335eeb56b 0x7f9480e2a1ca");
    }

    #[test]
    fn a_missing_graphics_library_gets_a_hint_and_nothing_else_does() {
        assert!(super::hint("Library libxkbcommon-x11.so could not be loaded").is_some());
        assert!(super::hint("index out of bounds").is_none());
    }
}
