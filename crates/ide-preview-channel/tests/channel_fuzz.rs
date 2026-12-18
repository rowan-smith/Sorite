//! A bounded mutation fuzzer for the preview channel (NF-025).
//!
//! A preview or panel host is a separate process running a web engine on
//! untrusted pages; everything it writes back is untrusted. Seeds are
//! every message kind of both directions, encoded; mutations flip,
//! insert, delete and splice bytes and tokens of JSON and of the page
//! script's own messages. The oracles:
//!
//! - decoding never panics and is quick;
//! - an accepted message is within its bounds and encodes back to a
//!   message that decodes to the same value;
//! - a line reader never returns more than its limit;
//! - the page and panel messages are bounded, and only the page itself
//!   may be navigated to;
//! - text handed to a page script is a JSON string that reads back as
//!   the same text (it cannot break out of the call).
//!
//! The fast tier runs a short fixed-seed campaign; the scheduled extended
//! run uses the ignored test with `CHANNEL_FUZZ_ITERATIONS` (default
//! 200 000) and a seed from `CHANNEL_FUZZ_SEED`. A failure prints the
//! seed and iteration so it can be replayed and turned into a test.

use std::time::{Duration, Instant};

use ide_preview_channel::page::{self, PageEvent};
use ide_preview_channel::{
    FromHost, Limits, Sandbox, Target, ToHost, panel, read_line, scheme_answer,
};

const DICTIONARY: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    "\"",
    "\\",
    "\\u0000",
    "\\u001b",
    "\\ud800",
    "\n",
    "null",
    "true",
    "-1",
    "1e999",
    "18446744073709551616",
    "\"t\":",
    "\"t\":\"Link\"",
    "\"t\":\"Hello\"",
    "\"t\":\"PanelMessage\"",
    "\"t\":\"Show\"",
    "\"t\":\"Place\"",
    "\"sandbox\":{\"s\":\"Enforced\",\"how\":\"x\"}",
    "\"dest\":",
    "\"data\":",
    "\"html\":",
    "\"extra\":1",
    "\"version\":2",
    "click:",
    "link:",
    "missing:",
    "escape",
    "sorite-panel://",
    "sorite-preview://",
    "about:blank",
    "javascript:",
    "%2e%2e/",
    "\u{202e}",
    "\u{2028}",
    "</script>",
    "\u{feff}",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn seeds() -> Vec<Vec<u8>> {
    let from = [
        FromHost::Hello {
            version: 2,
            sandbox: Sandbox::Enforced {
                how: "bubblewrap".into(),
            },
        },
        FromHost::Hello {
            version: 2,
            sandbox: Sandbox::Refused {
                reason: "no user namespaces".into(),
            },
        },
        FromHost::Ready { generation: 7 },
        FromHost::Clicked { src: 120 },
        FromHost::Link {
            dest: "https://example.invalid/a#b".into(),
        },
        FromHost::NoAnchor { id: "usage".into() },
        FromHost::FocusReturn,
        FromHost::Pong { n: 3 },
        FromHost::PanelMessage {
            data: "{\"kind\":\"refresh\"}".into(),
        },
    ];
    let to = [
        ToHost::Show {
            generation: 1,
            html: "<h1 data-src=\"0\">Title</h1><p>text</p>".into(),
            theme: page::Theme::plain(),
            reveal: Some(4),
        },
        ToHost::Reveal {
            target: Target::Anchor { id: "usage".into() },
        },
        ToHost::Reveal {
            target: Target::Block { src: 9 },
        },
        ToHost::Place {
            parent: Some(42),
            x: 1,
            y: 2,
            width: 300,
            height: 200,
        },
        ToHost::Visible { shown: true },
        ToHost::Focus,
        ToHost::Ping { n: 1 },
        ToHost::Panel {
            generation: 2,
            html: "<p>panel</p>".into(),
        },
        ToHost::PanelMessage { data: "hi".into() },
    ];
    let mut out: Vec<Vec<u8>> = from.iter().map(|m| m.encode().into_bytes()).collect();
    out.extend(to.iter().map(|m| m.encode().unwrap().into_bytes()));
    out.extend(
        [
            "click:12",
            "link:https://a.invalid",
            "missing:intro",
            "escape",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec()),
    );
    out
}

fn mutate(rng: &mut Rng, seeds: &[Vec<u8>], input: &mut Vec<u8>) {
    for _ in 0..1 + rng.below(4) {
        let len = input.len();
        match rng.below(6) {
            0 if len > 0 => {
                let at = rng.below(len);
                input[at] ^= 1 << rng.below(8);
            }
            1 => {
                let token = DICTIONARY[rng.below(DICTIONARY.len())].as_bytes();
                let at = rng.below(len + 1);
                input.splice(at..at, token.iter().copied());
            }
            2 if len > 0 => {
                let at = rng.below(len);
                let end = (at + 1 + rng.below(64)).min(len);
                input.drain(at..end);
            }
            3 if len > 0 => {
                let at = rng.below(len);
                let end = (at + 1 + rng.below(256)).min(len);
                let copy = input[at..end].to_vec();
                let to = rng.below(len + 1);
                input.splice(to..to, copy);
            }
            4 => {
                let other = &seeds[rng.below(seeds.len())];
                if !other.is_empty() {
                    let cut = rng.below(other.len());
                    let at = rng.below(len + 1);
                    input.truncate(at);
                    input.extend_from_slice(&other[cut..]);
                }
            }
            _ => {
                // Repeat a token many times (sizes, nesting, limits).
                let token = DICTIONARY[rng.below(DICTIONARY.len())].as_bytes();
                let most = if rng.below(8) == 0 { 4_000 } else { 200 };
                let times = 1 + rng.below(most);
                let at = rng.below(len + 1);
                input.splice(at..at, token.repeat(times));
            }
        }
    }
}

fn control_free(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

/// Every oracle, on one input.
fn check(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let line = text.as_ref();

    // From a host: untrusted. Accepted means bounded, and stable.
    if let Ok(message) = FromHost::decode(line) {
        assert!(line.len() <= Limits::MAX_FROM_HOST_LINE + 1);
        match &message {
            FromHost::Link { dest } => {
                assert!(!dest.is_empty() && dest.len() <= Limits::MAX_LINK);
                assert!(control_free(dest));
            }
            FromHost::NoAnchor { id } => {
                assert!(id.len() <= Limits::MAX_LINK && control_free(id));
            }
            FromHost::PanelMessage { data } => assert!(data.len() <= Limits::MAX_FROM_PANEL),
            FromHost::Hello {
                sandbox: Sandbox::Enforced { how: t } | Sandbox::Refused { reason: t },
                ..
            } => assert!(t.len() <= Limits::MAX_REASON),
            _ => {}
        }
        let again = FromHost::decode(&message.encode()).expect("an accepted message re-encodes");
        assert_eq!(again, message);
    }

    // To a host: the host refuses what the workbench would never send.
    if let Ok(message) = ToHost::decode(line) {
        let encoded = message.encode().expect("an accepted message re-encodes");
        assert_eq!(ToHost::decode(&encoded).unwrap(), message);
    }

    // The line reader never holds more than its limit.
    let limit = 1 + (input.len() % 97);
    let mut reader = std::io::BufReader::with_capacity(7, input);
    while let Ok(Some(l)) = read_line(&mut reader, limit) {
        assert!(l.len() <= limit);
    }

    // The page script's messages.
    match page::page_event(line) {
        Some(PageEvent::Link(dest)) | Some(PageEvent::Missing(dest)) => {
            assert!(!dest.is_empty() && dest.len() <= Limits::MAX_LINK && control_free(&dest));
        }
        Some(PageEvent::Clicked(_)) | Some(PageEvent::Escape) | None => {}
    }
    if let Some(data) = panel::from_page(line) {
        assert!(data.len() <= Limits::MAX_FROM_PANEL);
    }

    // Only the page itself may be navigated to.
    if page::navigation_allowed(line) {
        assert!(line == page::PAGE_URL || line == "about:blank");
    }
    if panel::navigation_allowed(line, "sorite.test") {
        assert!(line == panel::page_url("sorite.test") || line == "about:blank");
    }
    assert!(!panel::navigation_allowed(
        &panel::page_url("other.ext"),
        "sorite.test"
    ));
    if panel::valid_extension(line) {
        assert!(line.len() <= panel::MAX_EXTENSION_ID);
        assert!(!line.contains('/') && !line.contains(':') && !line.contains('%'));
        assert!(panel::navigation_allowed(&panel::page_url(line), line));
    }

    // The scheme handler: a request is the page only at its exact address,
    // and every answer carries the content policy and no caching.
    for (serves, policy) in [
        (page::PAGE_URL.to_owned(), page::CONTENT_POLICY),
        (panel::page_url("sorite.test"), panel::POLICY),
    ] {
        let answer = scheme_answer(line, &serves, policy);
        assert_eq!(answer.page, line == serves);
        assert_eq!(answer.status, if answer.page { 200 } else { 404 });
        assert!(
            answer
                .headers
                .contains(&("Content-Security-Policy", policy))
        );
        assert!(answer.headers.contains(&("Cache-Control", "no-store")));
    }

    // Text given to a page script reads back as the same text.
    let call = panel::deliver(line);
    let quoted = call
        .strip_prefix("window.dispatchEvent(new MessageEvent(\"message\",{data:")
        .and_then(|r| r.strip_suffix("}))"))
        .expect("the call's shape");
    assert_eq!(serde_json::from_str::<String>(quoted).unwrap(), line);
    let reveal = page::reveal_anchor(line);
    let quoted = reveal
        .strip_prefix("window.__sorite&&window.__sorite.anchor(")
        .and_then(|r| r.strip_suffix(')'))
        .expect("the call's shape");
    assert_eq!(serde_json::from_str::<String>(quoted).unwrap(), line);
}

fn campaign(seed: u64, iterations: u64) {
    let seeds = seeds();
    let mut rng = Rng(seed | 1);
    let slowest_allowed = Duration::from_millis(250);
    for i in 0..iterations {
        let mut input = seeds[rng.below(seeds.len())].clone();
        mutate(&mut rng, &seeds, &mut input);
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(|| check(&input));
        let took = started.elapsed();
        if outcome.is_err() || took > slowest_allowed {
            panic!(
                "channel fuzz failed at seed {seed} iteration {i} (took {took:?}); input: {:?}",
                String::from_utf8_lossy(&input)
            );
        }
    }
}

#[test]
fn hostile_channel_input_is_refused_or_bounded() {
    campaign(0x5eed_0025, 3_000);
}

#[test]
#[ignore = "long campaign: the scheduled extended run"]
fn long_channel_campaign() {
    let iterations = std::env::var("CHANNEL_FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200_000);
    let seed = std::env::var("CHANNEL_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5eed_0025);
    println!("channel fuzz: seed {seed}, {iterations} iterations");
    campaign(seed, iterations);
}

/// NF-025: addresses near the served one are not the page.
#[test]
fn the_scheme_serves_the_page_only_at_its_exact_address() {
    let panel_url = panel::page_url("sorite.test");
    for (serves, policy) in [
        (page::PAGE_URL, page::CONTENT_POLICY),
        (panel_url.as_str(), panel::POLICY),
    ] {
        assert_eq!(scheme_answer(serves, serves, policy).status, 200);
        let near = [
            format!("{serves}?x=1"),
            format!("{serves}#top"),
            format!("{serves}/"),
            serves.to_uppercase(),
            serves.replace("index.html", "index%2Ehtml"),
            serves.replace("index.html", "../index.html"),
            serves.replace("index.html", "other.html"),
            serves.replace("://", "://user@"),
            format!(" {serves}"),
            panel::page_url("other.ext"),
            String::new(),
        ];
        for asked in near {
            let answer = scheme_answer(&asked, serves, policy);
            assert_eq!(answer.status, 404, "{asked:?}");
            assert!(!answer.page, "{asked:?}");
        }
    }
}
