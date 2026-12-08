//! Terminals over the bridge: the core's emulator, drawn from screen
//! snapshots; input as text, keys and pastes; resize, scroll and close;
//! trust before opening; and no output burst left unannounced.
#![cfg(unix)]

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::terminal::{WireScreen, WireTermInput, WireTermKey};

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<R, BridgeError> + Send + 'static,
    ) -> Result<R, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    fn screen(&self, id: &str) -> WireScreen {
        let id = id.to_owned();
        self.call(move |o| o.terminal_screen(&id)).unwrap()
    }

    fn text(&self, id: &str) -> String {
        self.screen(id).rows.join("\n")
    }

    fn type_text(&self, id: &str, text: &str) {
        let (id, text) = (id.to_owned(), text.to_owned());
        self.call(move |o| o.terminal_input(&id, &WireTermInput::Text { text }))
            .unwrap();
    }

    /// Read the screen on each `terminalChanged` until it shows `needle`.
    fn until_shown(&self, id: &str, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.text(id).contains(needle) {
            let left = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| panic!("{needle} never shown: {}", self.text(id)));
            let _ = self.events.recv_timeout(left);
        }
    }
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        owner,
        g,
        events,
    }
}

fn trust(s: &Session, on: bool) {
    s.call(move |o| {
        o.ide.set_workspace_trust(on).unwrap();
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_terminal_runs_the_shell_and_draws_the_cores_screen() {
    let s = session();
    // A restricted folder opens no terminal.
    let refused = s.call(|o| o.open_terminal(24, 80)).unwrap_err();
    assert!(matches!(refused, BridgeError::Refused(_)), "{refused:?}");
    assert!(s.call(|o| o.open_terminal(0, 80)).is_err());
    assert!(s.call(|o| o.open_terminal(24, 5000)).is_err());
    trust(&s, true);
    let term = s.call(|o| o.open_terminal(24, 80)).unwrap();
    assert!(term.exit.is_none());
    let id = term.id.clone();
    assert_eq!(s.screen(&id).size, (24, 80));

    // Typed text runs in the folder; quotes keep the echoed command line
    // from matching the output.
    s.type_text(&id, "echo sor''ite-$((6*7)) && pwd\r");
    s.until_shown(&id, "sorite-42");
    s.until_shown(&id, "/ws");

    // A burst of output that ends quickly is still announced at its end:
    // the screen read after the last `terminalChanged` shows the last line.
    s.type_text(
        &id,
        "for i in 1 2 3 4 5 6 7 8 9 10; do echo ln$i''x; sleep 0.003; done\r",
    );
    let mut last = String::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match s.events.recv_timeout(Duration::from_millis(500)) {
            Ok(Event::TerminalChanged { id: changed }) => {
                assert_eq!(changed, id);
                last = s.text(&id);
            }
            Ok(_) => {}
            Err(_) if last.contains("ln10x") => break,
            Err(_) => assert!(Instant::now() < deadline, "stale screen: {last}"),
        }
    }

    // Ctrl+C interrupts the program; the shell answers again.
    s.type_text(&id, "sleep 30\r");
    std::thread::sleep(Duration::from_millis(300));
    let i = id.clone();
    s.call(move |o| {
        o.terminal_input(
            &i,
            &WireTermInput::Chord {
                ch: 'c',
                ctrl: true,
                alt: false,
            },
        )
    })
    .unwrap();
    s.type_text(&id, "echo aft''er\r");
    s.until_shown(&id, "after");

    // Keys: Up recalls the last command (the shell's history), Enter runs it.
    let i = id.clone();
    let key = move |k: WireTermKey| WireTermInput::Key {
        key: k,
        ctrl: false,
        alt: false,
        shift: false,
    };
    let (i2, up) = (i.clone(), key(WireTermKey::Up));
    let _ = s.call(move |o| o.terminal_input(&i2, &up));
    // A paste arrives as typed text (bracketed when asked for).
    let i2 = i.clone();
    s.call(move |o| {
        o.terminal_input(
            &i2,
            &WireTermInput::Paste {
                text: "\x15echo pas''ted".into(),
            },
        )
    })
    .unwrap();
    let (i2, enter) = (i.clone(), key(WireTermKey::Enter));
    s.call(move |o| o.terminal_input(&i2, &enter)).unwrap();
    s.until_shown(&id, "pasted");

    // Resize reaches the emulator (and the program); bad sizes are refused.
    let i2 = i.clone();
    s.call(move |o| o.terminal_resize(&i2, 10, 40)).unwrap();
    assert_eq!(s.screen(&id).size, (10, 40));
    s.type_text(&id, "stty size\r");
    s.until_shown(&id, "10 40");
    let i2 = i.clone();
    assert!(s.call(move |o| o.terminal_resize(&i2, 10, 0)).is_err());
    // Scrolling back moves the view; typing returns it to the live screen.
    // Wait for a marker the command line's echo cannot contain, so the
    // output is complete (the echo "seq 1 50" already shows "50").
    s.type_text(&id, "seq 1 50; printf 'seq-%s\\n' end\r");
    s.until_shown(&id, "seq-end");
    let i2 = i.clone();
    s.call(move |o| o.terminal_scroll(&i2, 20)).unwrap();
    let back = s.screen(&id);
    assert_eq!(back.scrolled_back, 20);
    assert!(!back.cursor_visible);
    s.type_text(&id, " ");
    assert_eq!(s.screen(&id).scrolled_back, 0);
    // Oversized input is refused by the core's bound.
    let i2 = i.clone();
    let big = "x".repeat(1 << 20);
    assert!(
        s.call(move |o| o.terminal_input(&i2, &WireTermInput::Text { text: big }))
            .is_err()
    );

    // Closing kills the shell and forgets the terminal.
    let i2 = i.clone();
    s.call(move |o| o.close_terminal(&i2)).unwrap();
    assert!(s.call(|o| Ok(o.terminal_list())).unwrap().is_empty());
    let i2 = i.clone();
    assert!(s.call(move |o| o.terminal_screen(&i2)).is_err());
    assert!(s.call(|o| o.terminal_screen("x")).is_err());
}

#[test]
fn restricting_the_folder_closes_its_terminals_and_exits_are_reported() {
    let s = session();
    trust(&s, true);
    let a = s.call(|o| o.open_terminal(24, 80)).unwrap().id;
    let b = s.call(|o| o.open_terminal(24, 80)).unwrap().id;
    // A shell that exits stays listed with its exit status.
    s.type_text(&b, "exit 3\r");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let list = s.call(|o| Ok(o.terminal_list())).unwrap();
        let exited = list.iter().find(|t| t.id == b).and_then(|t| t.exit.clone());
        if let Some(exit) = exited {
            assert_eq!((exit.code, exit.success, exit.killed), (3, false, false));
            break;
        }
        let left = deadline
            .checked_duration_since(Instant::now())
            .expect("exit");
        let _ = s.events.recv_timeout(left);
    }
    assert_eq!(s.screen(&b).exit.map(|e| e.code), Some(3));
    let a2 = a.clone();
    assert!(
        s.call(move |o| o.terminal_input(&a2, &WireTermInput::Text { text: "x".into() }))
            .is_ok()
    );
    // Revoking trust closes every terminal: `terminalsChanged`, then none.
    trust(&s, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !s.call(|o| Ok(o.terminal_list())).unwrap().is_empty() {
        let left = deadline
            .checked_duration_since(Instant::now())
            .expect("closed");
        let _ = s.events.recv_timeout(left);
    }
    assert!(s.call(move |o| o.terminal_screen(&a)).is_err());
}
