use std::time::{Duration, Instant};

use super::page::{self, PageEvent, Theme};
use super::*;

fn theme() -> Theme {
    Theme::plain()
}

#[test]
fn messages_round_trip_one_per_line() {
    let to = [
        ToHost::Show {
            generation: 3,
            html: "<p data-src=\"0\">a\nb</p>".into(),
            theme: theme(),
            reveal: Some(0),
        },
        ToHost::Reveal {
            target: Target::Block { src: 12 },
        },
        ToHost::Reveal {
            target: Target::Anchor {
                id: "set up".into(),
            },
        },
        ToHost::Place {
            parent: Some(0x1200007),
            x: 10,
            y: 20,
            width: 640,
            height: 480,
        },
        ToHost::Place {
            parent: None,
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        ToHost::Visible { shown: false },
        ToHost::Focus,
        ToHost::Ping { n: 9 },
    ];
    for m in to {
        let line = m.encode().unwrap();
        assert_eq!(line.matches('\n').count(), 1, "{line}");
        assert_eq!(ToHost::decode(&line).unwrap(), m);
    }
    let from = [
        FromHost::Hello {
            version: VERSION,
            sandbox: Sandbox::Enforced {
                how: "bubblewrap".into(),
            },
        },
        FromHost::Hello {
            version: VERSION,
            sandbox: Sandbox::Refused {
                reason: "no bwrap\nInstall it".into(),
            },
        },
        FromHost::Ready { generation: 3 },
        FromHost::Clicked { src: 40 },
        FromHost::Link {
            dest: "docs/a.md#x".into(),
        },
        FromHost::NoAnchor { id: "zzz".into() },
        FromHost::FocusReturn,
        FromHost::Pong { n: 9 },
    ];
    for m in from {
        let line = m.encode();
        assert_eq!(line.matches('\n').count(), 1, "{line}");
        assert_eq!(FromHost::decode(&line).unwrap(), m);
    }
}

#[test]
fn the_host_may_say_only_what_is_listed_within_its_limits() {
    let refused = [
        r#"{"t":"Run","cmd":"rm"}"#.to_owned(),
        r#"{"t":"Ready","generation":1,"extra":true}"#.to_owned(),
        r#"{"t":"Clicked","src":-1}"#.to_owned(),
        r#"{"t":"Link","dest":""}"#.to_owned(),
        r#"{"t":"Link","dest":"a\u0007b"}"#.to_owned(),
        r#"{"t":"Link","dest":"a\nb"}"#.to_owned(),
        format!(
            r#"{{"t":"Link","dest":"{}"}}"#,
            "a".repeat(Limits::MAX_LINK + 1)
        ),
        format!(
            r#"{{"t":"Hello","version":1,"sandbox":{{"s":"Enforced","how":"{}"}}}}"#,
            "a".repeat(2000)
        ),
        format!(
            r#"{{"t":"Pong","n":1,"pad":"{}"}}"#,
            "a".repeat(Limits::MAX_FROM_HOST_LINE)
        ),
        "not json".to_owned(),
        String::new(),
    ];
    for line in refused {
        assert!(FromHost::decode(&line).is_err(), "accepted {line:.80}");
    }
    // A line over the limit is refused before it is parsed.
    let long = "x".repeat(Limits::MAX_FROM_HOST_LINE + 1);
    assert_eq!(
        FromHost::decode(&long),
        Err(Violation::TooLong {
            limit: Limits::MAX_FROM_HOST_LINE,
            got: long.len()
        })
    );
}

#[test]
fn the_workbench_never_sends_an_oversized_page_or_placement() {
    let big = ToHost::Show {
        generation: 1,
        html: "a".repeat(Limits::MAX_HTML + 1),
        theme: theme(),
        reveal: None,
    };
    assert!(matches!(big.encode(), Err(Violation::TooLong { .. })));
    // The largest page, escaped as badly as JSON can, still fits a line.
    let worst = ToHost::Show {
        generation: 1,
        html: "\"".repeat(Limits::MAX_HTML),
        theme: theme(),
        reveal: None,
    };
    let line = worst.encode().unwrap();
    assert!(line.len() <= Limits::MAX_TO_HOST_LINE, "{}", line.len());
    assert!(ToHost::decode(&line).is_ok());
    for (w, h, x) in [
        (0, 10, 0),
        (10, 0, 0),
        (Limits::MAX_SIDE + 1, 10, 0),
        (10, 10, 20_000),
    ] {
        let m = ToHost::Place {
            parent: None,
            x,
            y: 0,
            width: w,
            height: h,
        };
        assert!(m.encode().is_err(), "{m:?}");
    }
    let mut bad = theme();
    bad.link = "red;}body{display:none".into();
    let m = ToHost::Show {
        generation: 1,
        html: String::new(),
        theme: bad.clone(),
        reveal: None,
    };
    assert!(m.encode().is_err());
    bad = theme();
    bad.font_size = 400.0;
    assert!(
        ToHost::Show {
            generation: 1,
            html: String::new(),
            theme: bad,
            reveal: None
        }
        .encode()
        .is_err()
    );
}

#[test]
fn the_first_message_is_a_greeting_of_this_version() {
    let ok = FromHost::Hello {
        version: VERSION,
        sandbox: Sandbox::Enforced { how: "x".into() },
    };
    assert!(accept_hello(&ok).is_ok());
    let old = FromHost::Hello {
        version: VERSION + 1,
        sandbox: Sandbox::Enforced { how: "x".into() },
    };
    assert_eq!(
        accept_hello(&old),
        Err(Violation::WrongVersion(VERSION + 1))
    );
    assert!(accept_hello(&FromHost::Ready { generation: 0 }).is_err());
}

#[test]
fn the_rate_limit_allows_a_burst_then_the_average() {
    let start = Instant::now();
    let mut limit = RateLimit::with(start, 10, 5);
    for _ in 0..5 {
        limit.take(start).unwrap();
    }
    assert_eq!(limit.take(start), Err(Violation::TooFrequent));
    // A tenth of a second earns one more.
    let later = start + Duration::from_millis(100);
    limit.take(later).unwrap();
    assert_eq!(limit.take(later), Err(Violation::TooFrequent));
    // Rest refills only up to the burst.
    let rested = later + Duration::from_secs(60);
    for _ in 0..5 {
        limit.take(rested).unwrap();
    }
    assert!(limit.take(rested).is_err());
}

#[test]
fn a_slow_host_gets_only_the_latest_of_each_kind() {
    let mut out = Outbox::default();
    for generation in 0..100 {
        out.push(ToHost::Show {
            generation,
            html: "x".into(),
            theme: theme(),
            reveal: None,
        });
        out.push(ToHost::Place {
            parent: None,
            x: 0,
            y: 0,
            width: 10 + generation as u32,
            height: 10,
        });
        out.push(ToHost::Reveal {
            target: Target::Block { src: generation },
        });
        out.push(ToHost::Ping { n: generation });
    }
    out.push(ToHost::Visible { shown: false });
    out.push(ToHost::Visible { shown: true });
    out.push(ToHost::Focus);
    assert!(out.len() <= Limits::QUEUE);
    let all: Vec<ToHost> = std::iter::from_fn(|| out.pop()).collect();
    assert_eq!(all.len(), 6);
    assert!(all.contains(&ToHost::Show {
        generation: 99,
        html: "x".into(),
        theme: theme(),
        reveal: None
    }));
    assert!(all.contains(&ToHost::Visible { shown: true }));
    assert!(all.contains(&ToHost::Reveal {
        target: Target::Block { src: 99 }
    }));
    assert!(out.is_empty());
}

#[test]
fn lines_are_read_within_their_limit() {
    let mut input = std::io::Cursor::new(b"abc\n\nxyz".to_vec());
    assert_eq!(read_line(&mut input, 3).unwrap().as_deref(), Some("abc"));
    assert_eq!(read_line(&mut input, 3).unwrap().as_deref(), Some(""));
    assert!(
        read_line(&mut input, 3).is_err(),
        "input ended inside a line"
    );
    let mut input = std::io::Cursor::new(b"abcd\n".to_vec());
    assert_eq!(
        read_line(&mut input, 3),
        Err(Violation::TooLong { limit: 3, got: 4 })
    );
    let mut input = std::io::Cursor::new(vec![0xff, b'\n']);
    assert!(read_line(&mut input, 3).is_err());
    let mut input = std::io::Cursor::new(Vec::new());
    assert_eq!(read_line(&mut input, 3).unwrap(), None);
    // A huge line through a small buffer is refused without keeping it.
    let big = vec![b'a'; 1 << 20];
    let mut input = std::io::BufReader::with_capacity(64, std::io::Cursor::new(big));
    assert!(matches!(
        read_line(&mut input, 1000),
        Err(Violation::TooLong { .. })
    ));
}

#[test]
fn the_page_refuses_scripts_fetches_and_navigation() {
    let doc = page::document("<p data-src=\"0\">hi</p>", &theme());
    assert!(doc.contains(page::CONTENT_POLICY));
    for rule in [
        "default-src 'none'",
        "script-src 'none'",
        "img-src 'none'",
        "connect-src 'none'",
        "form-action 'none'",
    ] {
        assert!(page::CONTENT_POLICY.contains(rule), "{rule}");
    }
    assert!(
        !doc.contains("<script"),
        "the page itself carries no script"
    );
    assert!(doc.contains("<p data-src=\"0\">hi</p>"));
    assert!(page::navigation_allowed(page::PAGE_URL));
    for url in [
        "https://example.com",
        "file:///etc/passwd",
        "sorite-preview://page/other.html",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert!(!page::navigation_allowed(url), "{url}");
    }
    // A theme that fails its check gives plain colours, never its text.
    let mut bad = theme();
    bad.background = "red}*{display:none".into();
    let doc = page::document("", &bad);
    assert!(!doc.contains("display:none"));
    assert!(doc.contains(&Theme::plain().background));
}

#[test]
fn the_theme_follows_light_and_dark() {
    let mut light = theme();
    light.dark = false;
    light.background = "#ffffff".into();
    assert!(page::document("", &light).contains("color-scheme:light"));
    assert!(page::document("", &light).contains("background:#ffffff"));
    assert!(page::document("", &theme()).contains("color-scheme:dark"));
    assert!(page::is_colour("#A0b1C2"));
    for bad in ["#fff", "red", "#gggggg", "#1234567", ""] {
        assert!(!page::is_colour(bad), "{bad}");
    }
}

#[test]
fn the_page_script_may_say_four_things() {
    assert_eq!(page::page_event("click:40"), Some(PageEvent::Clicked(40)));
    assert_eq!(
        page::page_event("link:docs/a.md#x"),
        Some(PageEvent::Link("docs/a.md#x".into()))
    );
    assert_eq!(
        page::page_event("missing:set up"),
        Some(PageEvent::Missing("set up".into()))
    );
    assert_eq!(page::page_event("escape"), Some(PageEvent::Escape));
    for bad in [
        "click:-1",
        "click:x",
        "click:",
        "link:",
        "link:a\nb",
        "run:rm",
        "",
        "ESCAPE",
    ] {
        assert_eq!(page::page_event(bad), None, "{bad}");
    }
    let long = format!("link:{}", "a".repeat(Limits::MAX_LINK + 1));
    assert_eq!(page::page_event(&long), None);
}

#[test]
fn an_anchor_cannot_break_out_of_its_script_call() {
    let call = page::reveal_anchor("x\");alert(1);(\"");
    assert_eq!(
        call,
        r#"window.__sorite&&window.__sorite.anchor("x\");alert(1);(\"")"#
    );
    assert_eq!(
        page::reveal_block(7),
        "window.__sorite&&window.__sorite.block(7)"
    );
}

/// A small deterministic generator, so a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Fuzz the decoders: random bytes, and valid messages mutated byte by
/// byte. Decoding never panics, and whatever is accepted re-encodes to a
/// message that is accepted again and keeps every bound.
#[test]
fn fuzzed_lines_never_panic_and_accepted_ones_keep_their_bounds() {
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    let seeds: Vec<String> = vec![
        FromHost::Hello {
            version: VERSION,
            sandbox: Sandbox::Enforced {
                how: "bubblewrap".into(),
            },
        }
        .encode(),
        FromHost::Link {
            dest: "a.md#b".into(),
        }
        .encode(),
        FromHost::NoAnchor { id: "x".into() }.encode(),
        FromHost::Clicked { src: 5 }.encode(),
        ToHost::Show {
            generation: 1,
            html: "<p>x</p>".into(),
            theme: theme(),
            reveal: None,
        }
        .encode()
        .unwrap(),
        ToHost::Place {
            parent: Some(1),
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        }
        .encode()
        .unwrap(),
        ToHost::Reveal {
            target: Target::Anchor { id: "a".into() },
        }
        .encode()
        .unwrap(),
    ];
    let alphabet = b"{}[]\":,0123456789-+.eEtnfalsruTHkdsx\\u/\n \x00\xff";
    let mut accepted = 0;
    for round in 0..40_000 {
        let mut bytes: Vec<u8> = if round % 4 == 0 {
            (0..rng.below(200))
                .map(|_| alphabet[rng.below(alphabet.len())])
                .collect()
        } else {
            seeds[rng.below(seeds.len())].clone().into_bytes()
        };
        for _ in 0..=rng.below(4) {
            if bytes.is_empty() {
                break;
            }
            let at = rng.below(bytes.len());
            match rng.below(3) {
                0 => bytes[at] = alphabet[rng.below(alphabet.len())],
                1 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, alphabet[rng.below(alphabet.len())]),
            }
        }
        let line = String::from_utf8_lossy(&bytes);
        if let Ok(m) = FromHost::decode(&line) {
            accepted += 1;
            assert!(FromHost::decode(&m.encode()).is_ok(), "{m:?}");
            if let FromHost::Link { dest } = &m {
                assert!(dest.len() <= Limits::MAX_LINK && !dest.chars().any(char::is_control));
            }
        }
        if let Ok(m) = ToHost::decode(&line) {
            accepted += 1;
            assert!(m.encode().is_ok(), "{m:?}");
        }
        let _ = page::page_event(&line);
    }
    assert!(
        accepted > 100,
        "the mutations should keep some messages valid ({accepted})"
    );
}
