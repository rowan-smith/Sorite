//! Measurements of the plan in the extension runtime evaluation, M-1 to
//! M-5, as one JSON line each. `bench [CARRIER...]`; Linux only, because
//! memory is the proportional share from `/proc`.

#[cfg(all(target_os = "linux", feature = "wasm", feature = "interpreter"))]
fn main() {
    linux::main();
}

#[cfg(not(all(target_os = "linux", feature = "wasm", feature = "interpreter")))]
fn main() {
    eprintln!("only on Linux, with the runtime");
    std::process::exit(2);
}

#[cfg(all(target_os = "linux", feature = "wasm", feature = "interpreter"))]
mod linux {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use ert_contract::Call;
    use ert_host::process::Process;
    use ert_host::wasm::Wasm;
    use ert_host::{Carrier, Extension, Grants, Limits, built, component};
    use ide_contracts::runtime::CancelToken;
    use ide_process::Supervisor;

    const SOON: Duration = Duration::from_secs(30);
    const IDLE: Duration = Duration::from_millis(300);

    pub fn main() {
        let all = [
            "process",
            "process-confined",
            "node",
            "component",
            "component-cached",
            "both-cached",
            "both-confined",
            "interpreter",
            "interpreter-confined",
        ];
        let wanted: Vec<String> = std::env::args().skip(1).collect();
        if let [one, "--"] = &wanted.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            return measure(one);
        }
        // Each in a program of its own, so that none sees what an earlier
        // one left in memory.
        for name in all {
            if wanted.is_empty() || wanted.iter().any(|w| w == name) {
                let me = std::env::current_exe().expect("a path");
                let status = std::process::Command::new(me).args([name, "--"]).status();
                assert!(status.is_ok_and(|s| s.success()), "{name}");
            }
        }
    }

    fn carrier(name: &str, supervisor: &Supervisor, cache: &Path) -> Box<dyn Carrier> {
        let process = |program, args: Vec<String>, confined| {
            Box::new(Process {
                supervisor: supervisor.clone(),
                program,
                args,
                confined,
            })
        };
        let wasm = |cache| {
            Box::new(Wasm {
                path: component(),
                memory: Limits::default().memory as usize,
                cache,
                loaded: None,
            })
        };
        let args = vec![
            component().display().to_string(),
            cache.display().to_string(),
        ];
        match name {
            "process" => process(built("ert-guest"), vec![], None),
            "process-confined" => process(built("ert-guest"), vec![], Some(vec![])),
            "node" => {
                let script =
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../guest-node/extension.js");
                let node = std::env::var("NODE").unwrap_or_else(|_| "/usr/bin/node".into());
                process(node.into(), vec![script.display().to_string()], None)
            }
            "component" => wasm(None),
            "component-cached" => wasm(Some(cache.to_path_buf())),
            "both-cached" => process(built("wasm-host"), args, None),
            // Without its cache: it may not write one.
            "both-confined" => process(
                built("wasm-host"),
                vec![component().display().to_string()],
                Some(vec![component()]),
            ),
            "interpreter" | "interpreter-confined" => {
                let module = ert_host::module();
                let args = vec![module.display().to_string()];
                let confined = name.ends_with("confined").then(|| vec![module]);
                process(built("interpreter-host"), args, confined)
            }
            other => panic!("no carrier {other}"),
        }
    }

    fn measure(name: &str) {
        let supervisor = Supervisor::new();
        let folder = std::env::temp_dir().join(format!("ert-cache-{}", std::process::id()));
        let make = || {
            Extension::new(
                carrier(name, &supervisor, &folder),
                Limits::default(),
                Grants::default(),
                IDLE,
            )
        };
        let small = || Call::Echo { data: "x".into() };
        let first = |e: &mut Extension| {
            let asked = Instant::now();
            e.call(small(), SOON).expect("an answer");
            ms(asked.elapsed())
        };

        // M-1: installed and never used.
        let empty = pss(&supervisor);
        let inactive: Vec<Extension> = (0..10).map(|_| make()).collect();
        let installed = pss(&supervisor);
        drop(inactive);

        // M-3: the very first, then new ones after it.
        let mut one = make();
        let cold = first(&mut one);
        let active = pss(&supervisor);
        one.disable();
        let mut warm: Vec<f64> = (0..20)
            .map(|_| {
                let mut e = make();
                first(&mut e)
            })
            .collect();
        // Used before and gone idle: what a person meets most.
        let mut again: Vec<f64> = (0..10)
            .map(|_| {
                std::thread::sleep(IDLE + Duration::from_millis(100));
                // A new activation each time, or it would count as failing.
                one.disable();
                first(&mut one)
            })
            .collect();
        one.disable();

        // M-2: ten at once, then unused.
        let mut ten: Vec<Extension> = (0..10).map(|_| make()).collect();
        for e in &mut ten {
            first(e);
        }
        let ten_active = pss(&supervisor);
        std::thread::sleep(IDLE * 3);
        let ten_idle = pss(&supervisor);
        for e in &mut ten {
            e.disable();
        }
        drop(ten);
        let gone = pss(&supervisor);

        // M-4.
        let mut e = make();
        first(&mut e);
        let mut trips = |size: usize| {
            let data = "x".repeat(size);
            let mut all: Vec<f64> = (0..1000)
                .map(|_| {
                    let call = Call::Echo { data: data.clone() };
                    let asked = Instant::now();
                    e.call(call, SOON).expect("an answer");
                    ms(asked.elapsed()) * 1000.0
                })
                .collect();
            spread(&mut all)
        };
        let tiny = trips(1);
        let large = trips(64 * 1024);

        // Work inside the extension: the marks of a large text.
        let much = "    let value = compute(); // TODO look at this again\n".repeat(10_000);
        let mut work: Vec<f64> = (0..20)
            .map(|_| {
                let call = Call::Decorate {
                    first_line: 0,
                    text: much.clone(),
                };
                let asked = Instant::now();
                e.call(call, SOON).expect("an answer");
                ms(asked.elapsed())
            })
            .collect();

        // Nothing but computing: 50 million rounds.
        let mut compute: Vec<f64> = (0..5)
            .map(|_| {
                let call = Call::Misbehave {
                    how: "compute".into(),
                };
                let asked = Instant::now();
                e.call(call, SOON).expect("an answer");
                ms(asked.elapsed())
            })
            .collect();

        // M-5: a key 60 times a second for 5 s; each asks for the
        // decorations of 60 visible lines and takes what has arrived.
        let visible = "    let value = compute(); // TODO look at this again\n".repeat(60);
        let mut owner = Vec::new();
        let mut late = Vec::new();
        let mut asked = std::collections::HashMap::new();
        let start = Instant::now();
        for i in 0..300u32 {
            let now = Instant::now();
            let call = Call::Decorate {
                first_line: i,
                text: visible.clone(),
            };
            let ticket = e.ask(call, SOON, &CancelToken::new()).expect("room");
            while let Some(d) = e.poll() {
                if let Some(at) = asked.remove(&d.ticket) {
                    late.push(ms(now.duration_since(at)));
                }
            }
            owner.push(ms(now.elapsed()) * 1000.0);
            asked.insert(ticket, now);
            let next = start + Duration::from_micros(16_667) * (i + 1);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        drop(e);
        let _ = std::fs::remove_dir_all(&folder);
        println!(
            "{}",
            serde_json::json!({
                "carrier": name,
                "pss_kib": {"empty": empty, "ten_installed": installed, "one_active": active,
                    "ten_active": ten_active, "ten_idle": ten_idle, "ten_gone": gone},
                "first_ever_ms": cold,
                "new_ms": spread(&mut warm),
                "after_idle_ms": spread(&mut again),
                "small_us": tiny,
                "64k_us": large,
                "large_text_ms": spread(&mut work),
                "compute_ms": spread(&mut compute),
                "owner_us": spread(&mut owner),
                "answer_seen_ms": spread(&mut late),
            })
        );
    }

    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }

    /// Median, 95th, 99th, largest.
    fn spread(all: &mut [f64]) -> [f64; 4] {
        all.sort_by(f64::total_cmp);
        let at = |p: f64| all[((all.len() - 1) as f64 * p).round() as usize];
        [at(0.5), at(0.95), at(0.99), at(1.0)].map(|v| (v * 100.0).round() / 100.0)
    }

    /// This process and every one it started.
    fn pss(supervisor: &Supervisor) -> u64 {
        let of = |pid: u32| {
            std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
                .ok()
                .and_then(|t| {
                    let line = t.lines().find_map(|l| l.strip_prefix("Pss:"))?;
                    line.split_whitespace().next()?.parse::<u64>().ok()
                })
                .unwrap_or(0)
        };
        of(std::process::id()) + supervisor.live().iter().map(|(p, _)| of(*p)).sum::<u64>()
    }
}
