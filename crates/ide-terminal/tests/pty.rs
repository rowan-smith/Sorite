//! Smoke tests against a real shell in a real pseudo-terminal.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_terminal::{Terminal, TerminalError, TerminalLimits, TerminalSpec};

fn spec(limits: TerminalLimits) -> TerminalSpec {
    let mut spec = TerminalSpec::shell(std::env::temp_dir());
    #[cfg(unix)]
    {
        spec.program = Some(PathBuf::from("/bin/sh"));
        // A predictable prompt, no user start-up files.
        spec.env.push(("PS1".into(), "$ ".into()));
        spec.env.push(("ENV".into(), String::new()));
    }
    #[cfg(windows)]
    {
        spec.program = Some(PathBuf::from("cmd.exe"));
    }
    spec.limits = limits;
    spec
}

fn start(limits: TerminalLimits) -> Terminal {
    Terminal::spawn(spec(limits), Arc::new(|| {})).expect("a pseudo-terminal")
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn runs_commands_and_reports_the_exit_code() {
    let term = start(TerminalLimits::default());
    // Quotes keep the echoed command line from matching the output.
    #[cfg(unix)]
    term.write(b"echo axiom''-ok\r").unwrap();
    #[cfg(windows)]
    term.write(b"echo axiom^-ok\r\n").unwrap();
    wait("the output", || term.contents().contains("axiom-ok"));
    #[cfg(unix)]
    term.write(b"exit 3\r").unwrap();
    #[cfg(windows)]
    term.write(b"exit 3\r\n").unwrap();
    wait("the exit", || term.exit().is_some());
    let exit = term.exit().unwrap();
    assert_eq!((exit.code, exit.success, exit.killed), (3, false, false));
    assert!(matches!(term.write(b"x"), Err(TerminalError::Exited)));
}

#[cfg(unix)]
#[test]
fn resizing_reaches_the_program() {
    let term = start(TerminalLimits::default());
    term.resize(30, 100);
    assert_eq!(term.snapshot().size, (30, 100));
    term.write(b"stty size\r").unwrap();
    wait("stty", || term.contents().contains("30 100"));
}

#[cfg(unix)]
#[test]
fn scrollback_and_input_are_bounded() {
    let term = start(TerminalLimits {
        scrollback: 50,
        max_input: 1024,
        input_queue: 4,
    });
    term.write(b"i=0; while [ $i -lt 500 ]; do echo line$i; i=$((i+1)); done; echo do''ne\r")
        .unwrap();
    wait("the loop", || {
        term.snapshot().rows.iter().any(|r| r == "done")
    });
    term.scroll(1_000_000);
    let snapshot = term.snapshot();
    assert_eq!(snapshot.scrolled_back, 50, "scrollback is capped");
    assert!(!snapshot.cursor_visible, "no cursor while scrolled back");
    term.scroll(-1_000_000);
    assert_eq!(term.snapshot().scrolled_back, 0);
    assert!(matches!(
        term.write(&vec![b'x'; 2048]),
        Err(TerminalError::InputTooLarge(2048))
    ));
}

#[cfg(unix)]
#[test]
fn closing_kills_the_shell_and_its_foreground_job() {
    let mut term = start(TerminalLimits::default());
    // A foreground job: `sh -c` prints its pid, then becomes `sleep`.
    term.write(b"sh -c 'echo p\"\"id=$$; exec sleep 1000'\r")
        .unwrap();
    wait("the job", || term.contents().contains("pid="));
    let contents = term.contents();
    let job: u32 = contents
        .split("pid=")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    term.kill();
    wait("the exit", || term.exit().is_some());
    assert!(term.exit().unwrap().killed);
    drop(term);
    // Closing the pseudo-terminal hangs up the session; the job goes too.
    #[cfg(target_os = "linux")]
    wait("the job to end", || {
        std::fs::read_to_string(format!("/proc/{job}/stat"))
            .map_or(true, |s| s.split_whitespace().nth(2) == Some("Z"))
    });
    let _ = job;
}

#[cfg(unix)]
#[test]
fn bracketed_paste_is_honoured() {
    let term = start(TerminalLimits::default());
    // Ask for bracketed paste the way readline does, then paste.
    term.write(b"printf '\\033[?2004h'; cat -v\r").unwrap();
    wait("bracketed mode", || term.snapshot().bracketed_paste);
    term.paste("one\ntwo").unwrap();
    term.write(b"\r").unwrap();
    wait("the paste", || term.contents().contains("^[[200~one"));
}

#[cfg(unix)]
#[test]
fn cursor_position_queries_are_answered() {
    let term = start(TerminalLimits::default());
    // Ask where the cursor is (as Windows ConPTY does at start-up) and
    // print the reply without its escape byte.
    term.write(
        b"clear; stty -icanon -echo; printf '\\033[6n'; r=$(dd bs=1 count=6 2>/dev/null | tr -d '\\033'); stty sane; echo got$r\r",
    )
    .unwrap();
    wait("the reply", || term.contents().contains("got[1;1R"));
}
