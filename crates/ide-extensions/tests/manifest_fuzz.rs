//! A bounded mutation fuzzer for the manifest parser (PF-013).
//!
//! Manifests are untrusted input. Seeds are every bundled and corpus
//! manifest; mutations flip, insert, delete and splice bytes and tokens
//! from a dictionary of manifest syntax. The oracle: parsing and
//! validation never panic, finish quickly, report positions inside the
//! text, and agree with each other (a manifest parses exactly when
//! `validate` reports no error).
//!
//! The fast tier runs a short fixed-seed campaign; the scheduled extended
//! run uses the ignored test with `MANIFEST_FUZZ_ITERATIONS` (default
//! 200 000) and a seed from `MANIFEST_FUZZ_SEED`. A failure prints the
//! seed and iteration so it can be replayed and turned into a test.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ide_extensions::{Manifest, Severity, check, validate};

const DICTIONARY: &[&str] = &[
    "manifest_version = 6\n",
    "manifest_version = 5\n",
    "[[contributes.color_themes]]\nid = \"n\"\nlabel = \"N\"\nkind = \"dark\"\nworkbench = { panel = \"#101010\" }\n",
    "[[contributes.typography]]\nid = \"t\"\nlabel = \"T\"\neditor = { family = \"Mono\", size = 13.5, line_height = 1.4, ligatures = true }\n",
    "[[contributes.views]]\nid = \"v\"\ntitle = \"V\"\nbadge = \"sorite.problem_counts\"\n[contributes.views.content]\ntree = [{ id = \"a\", label = \"A\" }, { id = \"b\", label = \"B\", parent = \"a\" }]\n",
    "[[contributes.tabs]]\nid = \"t\"\ntitle = \"T\"\n[contributes.tabs.content.table]\ncolumns = [\"A\", \"B\"]\nrows = [{ id = \"r\", label = \"R\", cells = [\"x\"] }]\n",
    "[[contributes.status_items]]\nid = \"s\"\ntext = \"S\"\nquery = \"sorite.problem_counts\"\nrefresh_on = [\"diagnostics\"]\n",
    "[[contributes.schemas]]\nid = \"r\"\nlabel = \"R\"\nfiles = [\"release.yaml\", \"**/desk/*.json\"]\nschema = { file = \"schemas/r.json\" }\n",
    "[[contributes.run_templates]]\nid = \"r\"\ntitle = \"R\"\ntype = \"custom\"\nprogram = \"npm\"\nargs = [\"run\"]\nenv = [{ name = \"A\", secret = \"a\" }]\n",
    "[[contributes.appearance_bundles]]\nid = \"b\"\nlabel = \"B\"\ncolor-theme = \"n\"\ntypography = \"a.b/t\"\n",
    "[[contributes.icon_packs]]\nid = \"a\"\nlabel = \"A\"\nslots = [\"file-icons\"]\nmapping = \"icons/a.toml\"\n",
    "slots = [\"file-icons\", \"symbol-icons\", \"file-icons\"]\n",
    "mapping = \"../../a.toml\"\nregistry = 4294967295\n",
    "extends = \"acme.icons/files\"\n",
    "manifest_version = 4\n",
    "manifest_version = 3\n",
    "license = \"(MIT OR Apache-2.0) AND\"\n",
    "license = \"LicenseRef-x WITH Classpath-exception-2.0\"\n",
    "homepage = \"javascript:alert(1)\"\n",
    "repository = \"https://u@h/%00\"\n",
    "tags = [\"a\", \"B\", \"-\", \"a\"]\n",
    "categories = [\"languages\", \"nope\"]\n",
    "[[authors]]\nname = \"x@y\"\nkind = \"organisation\"\n",
    "[compatibility]\nplatforms = [\"linux\", \"beos\"]\n",
    "[host]\napi = \"^0.1\"\n",
    "runs_on = \"workspace\"\n",
    "engine = \"^0.1\"\n",
    "requires = [{ id = \"a.b\", version = \"^1\" }]\n",
    "conflicts = [\"a.b\"]\n",
    "permissions = [{ name = \"process.launch:x\", reason = \"r\" }]\n",
    "activation = [\"onWorkspaceContains:a/*\", \"onCommand:x\"]\n",
    "[limits]\nmemory_mib = 4294967295\n",
    "[[contributes.commands]]\n",
    "[[contributes.settings]]\n",
    "value = { enum = { default = \"a\", values = [\"a\"] } }\n",
    "value = { list = { max_items = 18446744073709551615, max_length = 1 } }\n",
    "[[contributes.capabilities]]\n",
    "[[contributes.setting_groups]]\nid = \"g\"\ntitle = \"G\"\norder = -2147483648\n",
    "group = \"g\"\norder = 2147483647\n",
    "scopes = [\"workspace\", \"language\", \"workspace\"]\n",
    "visible_when = { setting = \"x\", equals = [1] }\n",
    "value = { integer = { default = 0, min = -9223372036854775808, max = 9223372036854775807, step = 9223372036854775807, slider = true } }\n",
    "value = { colour = { role = \"safety.trust\" } }\n",
    "value = { colour = { default = \"#GGGGGG\" } }\n",
    "value = { colour_sequence = { role = \"editor.bracketNesting\", default = [\"#000000\"] } }\n",
    "value = { colour_sequence = { default = [\"#000000\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\", \"#ffffff\"] } }\n",
    "value = { list = { max_items = 2, max_length = 2, reorderable = true } }\n",
    "\"acme.rust/cargo\"",
    "\"sorite.\"",
    "[[[[",
    "]]",
    "{ a = { b = { c = { d = [[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]] } } }",
    "\"\\u0000\"",
    "'''",
    "\"\"\"",
    "= ",
    "\n",
    "#",
    "é",
    "\u{1F600}",
    "pattern = \"(a+)+$\"\n",
    "id = \"\"\n",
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

/// The example of an icon pack (format 6).
const ICON_PACK: &str = "../../fixtures/docs-workspaces/icon-pack/extension.toml";

fn seeds() -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for path in common::bundled_manifests() {
        out.push(fs::read(path).unwrap());
    }
    for dir in [root.join("tests/corpus"), root.join("tests/corpus4")] {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let file = if path.is_dir() {
                path.join("extension.toml")
            } else {
                path
            };
            if let Ok(bytes) = fs::read(&file) {
                out.push(bytes);
            }
        }
    }
    out.push(fs::read(root.join(ICON_PACK)).unwrap());
    assert!(out.len() >= 10);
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
                // Repeat a token many times (counts, depth, size bounds).
                let token = DICTIONARY[rng.below(DICTIONARY.len())].as_bytes();
                let times = 1 + rng.below(200);
                let at = rng.below(len + 1);
                let block: Vec<u8> = token.repeat(times);
                input.splice(at..at, block);
            }
        }
    }
    input.truncate(300 * 1024);
}

fn oracle(text: &str) {
    let started = Instant::now();
    let (manifest, problems) = check(text);
    let diagnostics = validate(text);
    let parsed = Manifest::parse(text);
    assert_eq!(manifest.is_some(), parsed.is_ok());
    assert_eq!(
        manifest.is_some(),
        !diagnostics.iter().any(|d| d.severity == Severity::Error)
    );
    assert_eq!(problems.len(), diagnostics.len());
    for d in &diagnostics {
        assert!(d.range.start <= d.range.end && d.range.end <= text.len());
        assert!(d.line >= 1 && d.column >= 1);
        assert!(!d.message.is_empty());
    }
    if let Some(manifest) = manifest {
        let _ = manifest.is_compatible();
        let _ = manifest.activation_events();
        let _ = manifest.capability_bindings();
        let _ = manifest.limits.effective();
        assert!(manifest.permissions.len() <= ide_extensions::permissions::MAX_PERMISSIONS);
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "took {:?}",
        started.elapsed()
    );
}

fn campaign(seed: u64, iterations: usize) {
    let seeds = seeds();
    let mut rng = Rng(seed | 1);
    for seed_text in &seeds {
        oracle(&String::from_utf8_lossy(seed_text));
    }
    for iteration in 0..iterations {
        let mut input = seeds[rng.below(seeds.len())].clone();
        mutate(&mut rng, &seeds, &mut input);
        let text = String::from_utf8_lossy(&input);
        let result = std::panic::catch_unwind(|| oracle(&text));
        if result.is_err() {
            let path = std::env::temp_dir().join(format!("manifest-fuzz-{seed}-{iteration}.toml"));
            let _ = fs::write(&path, text.as_bytes());
            panic!(
                "seed {seed}, iteration {iteration}: failing input written to {}",
                path.display()
            );
        }
    }
}

#[test]
fn short_campaign() {
    campaign(0x5eed_0013, 3_000);
}

#[test]
#[ignore = "extended campaign: run with --ignored (scheduled CI)"]
fn long_campaign() {
    let iterations = std::env::var("MANIFEST_FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200_000);
    let seed = std::env::var("MANIFEST_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
        });
    eprintln!("manifest fuzz: seed {seed}, {iterations} iterations");
    campaign(seed, iterations);
}
