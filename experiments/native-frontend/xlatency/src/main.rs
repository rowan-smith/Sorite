//! Inject a key with XTEST and time how long the screen takes to change.
//!
//!     xlatency X Y WIDTH HEIGHT [COUNT] [INTERVAL_MS] [KEY]
//!
//! The rectangle is in screen pixels and should cover the row being typed
//! in. The clock starts when the key press is handed to the X server and
//! stops at the first capture of the rectangle that differs from the one
//! taken just before. This boundary is outside every application and the
//! same for all of them; its resolution is the capture period, which is
//! reported. The window under test must have the input focus.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};
use x11rb::protocol::xtest::ConnectionExt as _;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("usage: xlatency X Y WIDTH HEIGHT [COUNT] [INTERVAL_MS] [KEY]");
        std::process::exit(2);
    }
    let n = |i: usize, default: u32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default);
    let (x, y, w, h) = (n(0, 0) as i16, n(1, 0) as i16, n(2, 1) as u16, n(3, 1) as u16);
    let (count, interval) = (n(4, 100), u64::from(n(5, 120)));
    let key = args.get(6).and_then(|k| k.chars().next()).unwrap_or('x');

    let (conn, screen) = x11rb::connect(None)?;
    let setup = conn.setup();
    let root = setup.roots[screen].root;
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    let per = map.keysyms_per_keycode as usize;
    let keycode = map
        .keysyms
        .chunks(per)
        .position(|syms| syms.first() == Some(&(key as u32)))
        .map(|i| min + i as u8)
        .ok_or("no keycode for the key")?;
    let capture = || -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        Ok(conn.get_image(ImageFormat::Z_PIXMAP, root, x, y, w, h, !0)?.reply()?.data)
    };

    // Capture period: the resolution of every sample.
    let t = Instant::now();
    for _ in 0..50 {
        capture()?;
    }
    let period = t.elapsed().as_secs_f64() * 1000.0 / 50.0;

    let mut samples = Vec::new();
    let mut timeouts = 0;
    for _ in 0..count {
        let before = capture()?;
        let start = Instant::now();
        conn.xtest_fake_input(2, keycode, 0, root, 0, 0, 0)?;
        conn.xtest_fake_input(3, keycode, 0, root, 0, 0, 0)?;
        conn.flush()?;
        loop {
            let now = capture()?;
            let elapsed = start.elapsed();
            if now != before {
                samples.push(elapsed.as_secs_f64() * 1000.0);
                break;
            }
            if elapsed > Duration::from_secs(1) {
                timeouts += 1;
                break;
            }
        }
        // Nothing is changing in the rectangle: the caret is not in it.
        if timeouts >= 5 && samples.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(interval));
    }
    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    let q = |p: f64| sorted.get(((sorted.len().max(1) - 1) as f64 * p).round() as usize).copied().unwrap_or(f64::NAN);
    println!(
        "{{\"metric\":\"external_presentation\",\"samples\":{},\"timeouts\":{timeouts},\"capture_period_ms\":{period:.3},\"median_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"raw_ms\":{:?}}}",
        sorted.len(),
        q(0.5),
        q(0.95),
        q(0.99),
        q(1.0),
        samples.iter().map(|s| (s * 100.0).round() / 100.0).collect::<Vec<_>>()
    );
    Ok(())
}
