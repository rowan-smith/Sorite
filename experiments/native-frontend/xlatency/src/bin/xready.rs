//! Start an application and time, from outside it, when its window shows
//! text.
//!
//!     xready X Y WIDTH HEIGHT TIMEOUT_MS -- COMMAND [ARGS...]
//!
//! The clock starts just before the process is spawned. Two moments are
//! reported for the screen rectangle given (which should lie inside the
//! editor area):
//!
//! * `first_pixels_ms`: the rectangle is no longer what it was before the
//!   launch (a window has painted something there).
//! * `text_shown_ms`: at least `MIN_TEXT` pixels in the rectangle differ
//!   from its most frequent colour, and the picture then stays unchanged
//!   for `STABLE_MS`. The first is "there is text", the second guards
//!   against a splash or a half-drawn frame; the time reported is when the
//!   stable picture first appeared.
//!
//! The boundary is the X server's framebuffer, the same for every
//! application. The command is ended afterwards.

use std::collections::HashMap;
use std::process::Command;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

const MIN_TEXT: usize = 300;
const STABLE_MS: u64 = 400;

fn text_pixels(data: &[u8]) -> usize {
    let mut counts: HashMap<[u8; 4], usize> = HashMap::new();
    for p in data.chunks_exact(4) {
        *counts.entry([p[0], p[1], p[2], 0]).or_default() += 1;
    }
    let most = counts.values().copied().max().unwrap_or(0);
    data.len() / 4 - most
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let split = args.iter().position(|a| a == "--").ok_or("usage: xready X Y W H TIMEOUT_MS -- COMMAND")?;
    let n = |i: usize| args.get(i).and_then(|a| a.parse::<u32>().ok()).unwrap_or(0);
    let (x, y, w, h, timeout) = (n(0) as i16, n(1) as i16, n(2) as u16, n(3) as u16, u64::from(n(4)));
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let capture = || -> Result<Vec<u8>, Box<dyn std::error::Error>> { Ok(conn.get_image(ImageFormat::Z_PIXMAP, root, x, y, w, h, !0)?.reply()?.data) };
    let t = Instant::now();
    for _ in 0..20 {
        capture()?;
    }
    let period = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    let before = capture()?;

    let start = Instant::now();
    let mut child = Command::new(&args[split + 1]).args(&args[split + 2..]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn()?;
    let mut first_pixels = None;
    let mut candidate: Option<(f64, Vec<u8>)> = None;
    let mut shown = None;
    while start.elapsed() < Duration::from_millis(timeout) {
        let now = capture()?;
        let at = start.elapsed().as_secs_f64() * 1000.0;
        if first_pixels.is_none() && now != before {
            first_pixels = Some(at);
        }
        if first_pixels.is_some() && text_pixels(&now) >= MIN_TEXT {
            match &candidate {
                Some((since, picture)) if *picture == now => {
                    if at - since >= STABLE_MS as f64 {
                        shown = Some(*since);
                        break;
                    }
                }
                _ => candidate = Some((at, now)),
            }
        } else {
            candidate = None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = child.kill();
    let _ = child.wait();
    let f = |v: Option<f64>| v.map_or("null".into(), |v| format!("{v:.1}"));
    println!("{{\"metric\":\"external_startup\",\"first_pixels_ms\":{},\"text_shown_ms\":{},\"capture_period_ms\":{period:.3}}}", f(first_pixels), f(shown));
    Ok(())
}
