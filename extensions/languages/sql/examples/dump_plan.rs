//! Print what the plan inspector makes of a saved plan:
//! `cargo run -p ide-lang-sql --example dump_plan -- plan.json`.

use std::time::Instant;

use ide_artifacts::{ArtifactInput, ArtifactProvider, Budget, Limits};
use ide_contracts::runtime::CancelToken;
use ide_lang_sql::plan::{FINDINGS_KEY, PLAN_KEY, PlanProvider};

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: dump_plan <plan file>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).expect("read the plan");
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let input = ArtifactInput::new(name, bytes);
    let provider = PlanProvider::new();
    let budget = || Budget::new(Limits::default(), CancelToken::new(), Instant::now());
    let started = Instant::now();
    match provider.inspect(&input, &budget()) {
        Ok(inspection) => {
            println!("{} ({:?})", inspection.kind, started.elapsed());
            for (k, v) in &inspection.summary {
                println!("  {k}: {v}");
            }
            for key in [PLAN_KEY, FINDINGS_KEY] {
                let doc = provider.document(&input, key, &budget()).expect("document");
                println!("--- {key}\n{}", doc.text);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
