//! PF-009 budgets B-6 and B-7: cost of a capability call, advisory only.
//!
//! Compares calling the same operation directly (`Ide::known_tools`, what
//! `sorite.toolchain_snapshot` formats) with asking it through the registry
//! (`call_capability` + `poll_capability`, which validates, runs the access
//! check and the caller limits, bounds and counts), and the id lookup with
//! 10, 1,000 and 10,000 extra entries registered. Five rounds, so the
//! spread between rounds shows the noise.
//!
//! Run: `cargo run --release -p ide-core --example capability_dispatch`

use std::time::{Duration, Instant};

use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
use ide_core::capabilities::{
    Capability, CapabilityHandler, CapabilityRegistry, CostHints, NativeCapability, budget,
};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

const RUNS: usize = 20_000;
const ROUNDS: usize = 5;

fn time(mut f: impl FnMut()) -> (f64, f64) {
    let mut ns = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        f();
        ns.push(start.elapsed().as_nanos());
    }
    ns.sort_unstable();
    let at = |q: f64| ns[((ns.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
    (at(0.5), at(0.95))
}

fn report(name: &str, mut f: impl FnMut()) {
    let rounds: Vec<(f64, f64)> = (0..ROUNDS).map(|_| time(&mut f)).collect();
    let span = |v: Vec<f64>| {
        (
            v.iter().copied().fold(f64::INFINITY, f64::min),
            v.iter().copied().fold(0.0, f64::max),
        )
    };
    let (a, b) = span(rounds.iter().map(|r| r.0).collect());
    let (c, d) = span(rounds.iter().map(|r| r.1).collect());
    println!("{name:<44} {a:6.2}-{b:<6.2} {c:6.2}-{d:<6.2}");
}

fn entry(id: String) -> Capability {
    Capability {
        descriptor: ide_contracts::CapabilityDescriptor {
            id,
            version: 1,
            contract: ide_contracts::ContractId::parse("sorite.capability.query").unwrap(),
            description: "bench".into(),
            output: "text".into(),
            input_schema: serde_json::json!({"type": "object"}),
            class: ide_contracts::AccessClass::Query(ide_contracts::Sensitivity::Structure),
            cost: CostHints {
                may_block: false,
                expected_bytes: 0,
            },
            limits: budget(1024, 1024, 1, Duration::from_secs(1)),
            origin: ide_contracts::Origin::BuiltIn,
            tool: false,
            context: None,
        },
        handler: CapabilityHandler::Native(NativeCapability::Query {
            owner: "bench",
            validate: |d, a| ide_core::ai::tools::validate::none(d, a, "bench"),
            start: |_, _, _, _, _| {
                Ok(ide_core::ai::tools::ToolStart::Done(
                    ide_core::ai::tools::ToolOutput::default(),
                ))
            },
        }),
    }
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let cx = CallContext::new(Caller::User, CancelToken::new(), Deadline::NONE);
    println!("measure (min-max over {ROUNDS} rounds)          p50_us        p95_us");
    report("direct: known_tools", || {
        let _ = std::hint::black_box(ide.known_tools());
    });
    report("registry: sorite.toolchain_snapshot", || {
        let t = ide
            .call_capability(&cx, "sorite.toolchain_snapshot", serde_json::json!({}))
            .unwrap();
        let _ = std::hint::black_box(ide.poll_capability(t));
    });
    for n in [10usize, 1_000, 10_000] {
        let mut registry = CapabilityRegistry::default();
        let start = Instant::now();
        for i in 0..n {
            registry.register(entry(format!("bench.e{i}"))).unwrap();
        }
        let took = start.elapsed().as_secs_f64() * 1000.0;
        let last = format!("bench.e{}", n - 1);
        report(&format!("lookup, {n:>6} entries"), || {
            let _ = std::hint::black_box(registry.get(&last));
        });
        println!("register {n:>6} entries: {took:.2} ms");
    }
}
