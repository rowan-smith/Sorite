//! Appearance commands: theme colours for CSS variables, theme switching,
//! the core's decoration providers and breakpoints.

use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use sorite_web::appearance::WireDecorationStyle;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};

fn start() -> (
    tempfile::TempDir,
    OwnerHandle,
    String,
    mpsc::Receiver<Event>,
) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("lib.rs"), "// 😀 TODO: x\nfn f() {}\n").unwrap();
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
    (dir, owner, g, events)
}

fn drain(events: &mpsc::Receiver<Event>) -> Vec<Event> {
    let mut out = Vec::new();
    while let Ok(e) = events.recv_timeout(Duration::from_millis(300)) {
        out.push(e);
    }
    out
}

fn is_colour(s: &str) -> bool {
    s.len() == 9 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[test]
fn themes_become_colours_and_switching_persists() {
    let (dir, owner, g, events) = start();
    let a = owner.call_blocking(&g, |o| Ok(o.appearance())).unwrap();
    assert!(a.themes.iter().any(|t| t.id == "builtin.light" && !t.dark));
    assert!(a.themes.iter().any(|t| t.id == "builtin.dark" && t.dark));
    assert!(is_colour(&a.app.surface) && is_colour(&a.editor.background));
    assert!(a.editor.syntax.contains_key("keyword"));
    assert!(a.editor.syntax.keys().all(|k| !k.contains('.')));
    assert!(a.editor.syntax.values().all(|v| is_colour(v)));

    let other = if a.theme.dark {
        "builtin.light"
    } else {
        "builtin.dark"
    };
    let b = owner
        .call_blocking(&g, move |o| o.set_theme(other))
        .unwrap();
    assert_eq!(b.theme.id, other);
    assert_ne!(a.editor.background, b.editor.background);
    assert!(
        drain(&events)
            .iter()
            .any(|e| matches!(e, Event::AppearanceChanged))
    );
    let err = owner
        .call_blocking(&g, |o| o.set_theme("no.such/theme"))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    drop(owner);

    // Saved in the user's settings.
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(dir.path().join("ws")),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let c = owner.call_blocking(&g, |o| Ok(o.appearance())).unwrap();
    assert_eq!(c.theme.id, other);
}

#[test]
fn decorations_come_from_providers_in_utf16_and_breakpoints_toggle() {
    let (_dir, owner, g, events) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("lib.rs", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let d = doc.clone();
    let reply = owner
        .call_blocking(&g, move |o| o.document_decorations(&d, 0, 2))
        .unwrap();
    assert_eq!(reply.revision, opened.state.revision);
    assert_eq!(reply.items.len(), 1, "{:?}", reply.items);
    let todo = &reply.items[0];
    let utf16: Vec<u16> = opened.text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&utf16[todo.from..todo.to]).unwrap(),
        "TODO"
    );
    assert!(todo.background);
    assert!(matches!(
        todo.style,
        WireDecorationStyle::Info
            | WireDecorationStyle::Warning
            | WireDecorationStyle::Error
            | WireDecorationStyle::Highlight
    ));
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.document_decorations(&d, 0, 5000))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");

    let d = doc.clone();
    assert!(
        owner
            .call_blocking(&g, move |o| o.breakpoints(&d))
            .unwrap()
            .is_empty()
    );
    let d = doc.clone();
    assert!(
        owner
            .call_blocking(&g, move |o| o.toggle_breakpoint(&d, 2))
            .unwrap()
    );
    assert!(
        drain(&events)
            .iter()
            .any(|e| matches!(e, Event::BreakpointsChanged { doc: x } if *x == doc))
    );
    let d = doc.clone();
    assert_eq!(
        owner.call_blocking(&g, move |o| o.breakpoints(&d)).unwrap(),
        vec![2]
    );
    let d = doc.clone();
    assert!(
        !owner
            .call_blocking(&g, move |o| o.toggle_breakpoint(&d, 2))
            .unwrap()
    );
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.toggle_breakpoint(&d, 0))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
}

/// Rainbow Brackets reach the page as the core's text colours (ADR 0073,
/// NF-028): the page computes no nesting, and nothing is sent while the
/// extension is off.
#[test]
fn rainbow_brackets_arrive_as_the_cores_text_colours() {
    let colours = |enabled: bool| {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("lib.rs"), "fn f() { g(a[1], (b)); }\n").unwrap();
        let config = dir.path().join("config");
        fs::create_dir_all(&config).unwrap();
        if enabled {
            fs::write(
                config.join("settings.toml"),
                "[editor]\nrainbow_brackets = true\n",
            )
            .unwrap();
        }
        let owner = OwnerHandle::start(OwnerOptions {
            config: Some(config),
            workspace: Some(ws),
            ..Default::default()
        });
        let g = owner.generation().to_owned();
        let opened = owner
            .call_deferred_blocking(&g, |o, r| o.open_document("lib.rs", None, r))
            .unwrap();
        let d = opened.doc.clone();
        let reply = owner
            .call_blocking(&g, move |o| o.document_decorations(&d, 0, 1))
            .unwrap();
        let utf16: Vec<u16> = opened.text.encode_utf16().collect();
        reply
            .foreground
            .iter()
            .map(|f| {
                assert!(is_colour(&f.colour), "{}", f.colour);
                (
                    String::from_utf16(&utf16[f.from..f.to]).unwrap(),
                    f.colour.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert!(
        colours(false).is_empty(),
        "nothing while the extension is off"
    );
    let on = colours(true);
    let brackets: String = on.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(brackets, "(){([]())}", "{on:?}");
    // Nesting levels get different colours; a pair shares one.
    let colour_of = |i: usize| on[i].1.clone();
    assert_eq!(colour_of(0), colour_of(1), "the pair ( )");
    assert_ne!(colour_of(2), colour_of(3), "{{ and ( are different levels");
}
