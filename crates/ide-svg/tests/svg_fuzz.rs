//! A bounded mutation fuzzer for pack icons (P4-035, ADR 0065).
//!
//! Icons come from other people's extensions. The oracle: checking and
//! drawing never panic, and what is accepted is drawn within its bounds
//! and in reasonable time. The fast tier runs a short fixed campaign; the
//! scheduled run uses the ignored test with `SVG_FUZZ_ITERATIONS` and a
//! seed from `SVG_FUZZ_SEED`. A failure prints both, and keeps the input.

use std::time::{Duration, Instant};

use ide_svg::{Icon, MAX_COST, MAX_PIXELS};

const SEEDS: &[&str] = &[
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12"/><polyline points="14 2 14 8 20 8"/><circle cx="12" cy="12" r="3" stroke-dasharray="4 2"/></svg>"##,
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><defs><linearGradient id="a" x1="0" x2="100%"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="blue" stop-opacity=".5"/></linearGradient><radialGradient id="b" href="#a" cx=".5" fx="0" gradientTransform="rotate(20)"/><clipPath id="c" clip-path="url(#d)"><ellipse cx="8" cy="8" rx="4" ry="8"/></clipPath><clipPath id="d"><rect width="16" height="9" rx="2"/></clipPath></defs><g opacity=".5" clip-path="url(#c)" transform="translate(1 2) scale(.5)"><rect width="16" height="16" fill="url(#b)" stroke="url(#a)"/></g><line x1="1" y1="2" x2="5" y2="9" stroke="red"/></svg>"##,
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="8px" height="32"><path d="M1 1c2 3 4 5 6 7s2 1 0 9q1 1 2 2t-3-3z" fill-rule="evenodd"/><polygon points="0,0 8,0 4,9"/></svg>"##,
];

const DICTIONARY: &[&str] = &[
    "<g>",
    "</g>",
    "<g opacity=\".1\">",
    "<rect width=\"1\" height=\"1\"/>",
    "<use href=\"#a\"/>",
    "<clipPath id=\"x\">",
    " clip-path=\"url(#c)\"",
    " fill=\"url(#b)\"",
    " href=\"#b\"",
    " transform=\"scale(1000)\"",
    " transform=\"matrix(1e-3 0 0 1e3 0 0)\"",
    " stroke-dasharray=\".25\"",
    " stroke-width=\"16\"",
    " stroke-miterlimit=\"1e30\"",
    " stroke-linejoin=\"miter-clip\"",
    " gradientUnits=\"userSpaceOnUse\"",
    " r=\"-1\"",
    " offset=\"NaN\"",
    " display=\"none\"",
    "1e38",
    "-1e-38",
    "inf",
    "0",
    "999999",
    "a1 1 0 0 1 1e-20 0",
    "a0 0 0 1 1 9 9",
    "c1 1 1 1 1 1",
    "h1",
    "z",
    "&lt;",
    "&#x10FFFF;",
    "<![CDATA[",
    "]]>",
    "<!--",
    "-->",
    "\"",
    ">",
    "\u{202e}",
];

const NUMBERS: &[&str] = &[
    "0", "1", "3", "7", "12", "16", "100", "99999", "1000000", ".001", "-4", "1e4", "1e38",
    "1e-30", "-0", "2 5", ",",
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
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(rng: &mut Rng, input: &mut Vec<u8>) {
    for _ in 0..1 + rng.below(3) {
        let len = input.len();
        let at = rng.below(len + 1);
        match rng.below(9) {
            0 if at < len => input[at] ^= 1 << rng.below(8),
            1 if at < len => {
                input.drain(at..(at + 1 + rng.below(24)).min(len));
            }
            2 if at < len => {
                let copy = input[at..(at + 1 + rng.below(200)).min(len)].to_vec();
                let to = rng.below(len + 1);
                input.splice(to..to, copy.repeat(1 + rng.below(20)));
            }
            3..=6 => {
                // Another number in place of one: most stay well-formed.
                if let Some(digit) = (at..len).find(|i| input[*i].is_ascii_digit()) {
                    let token = NUMBERS[rng.below(NUMBERS.len())].bytes();
                    input.splice(digit..=digit, token);
                }
            }
            _ => {
                let token = DICTIONARY[rng.below(DICTIONARY.len())].as_bytes();
                let times = if rng.below(8) == 0 {
                    rng.below(2000)
                } else {
                    1
                };
                input.splice(at..at, token.repeat(times));
            }
        }
    }
}

/// Whether the input was accepted.
fn oracle(input: &[u8], slowest: &mut Duration) -> bool {
    let started = Instant::now();
    let Ok(icon) = Icon::parse(input) else {
        return false;
    };
    for side in [14, MAX_PIXELS] {
        match icon.draw(side) {
            Ok(raster) => {
                assert_eq!(raster.rgba.len(), (side * side * 4) as usize);
                assert!(icon.cost(side) <= MAX_COST);
            }
            Err(_) => assert!(icon.cost(side) > MAX_COST),
        }
    }
    *slowest = (*slowest).max(started.elapsed());
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    true
}

fn campaign(seed: u64, iterations: usize) {
    let mut rng = Rng(seed | 1);
    let mut slowest = Duration::ZERO;
    let mut accepted = 0;
    for text in SEEDS {
        assert!(oracle(text.as_bytes(), &mut slowest), "a seed is refused");
    }
    for iteration in 0..iterations {
        let mut input = SEEDS[rng.below(SEEDS.len())].as_bytes().to_vec();
        mutate(&mut rng, &mut input);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            oracle(&input, &mut slowest)
        }));
        match result {
            Ok(true) => accepted += 1,
            Ok(false) => {}
            Err(_) => {
                let path = std::env::temp_dir().join(format!("svg-fuzz-{seed}-{iteration}.svg"));
                let _ = std::fs::write(&path, &input);
                panic!(
                    "seed {seed}, iteration {iteration}: input written to {}",
                    path.display()
                );
            }
        }
    }
    println!(
        "svg fuzz: seed {seed}, {iterations} inputs, {accepted} accepted, slowest {slowest:?}"
    );
    // A campaign that only tests refusals would prove little.
    assert!(
        accepted * 20 > iterations,
        "{accepted} of {iterations} accepted"
    );
}

#[test]
fn short_campaign() {
    campaign(0x5eed_0035, 3_000);
}

#[test]
#[ignore = "extended campaign: run with --ignored (scheduled CI)"]
fn long_campaign() {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse().ok());
    let iterations = number("SVG_FUZZ_ITERATIONS").unwrap_or(200_000);
    let seed = number("SVG_FUZZ_SEED").unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
    });
    campaign(seed, iterations as usize);
}
