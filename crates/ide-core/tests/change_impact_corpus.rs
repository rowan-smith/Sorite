//! P4-030 corpus measurement (ignored; run by hand). For recorded
//! historical commits of a real repository, the impact of ONE changed
//! source file of a commit (its "seed") is predicted from the tree before
//! the commit, and compared with the other source files the same commit
//! changed: a commit that changes a declaration usually updates its users
//! in the same commit. This is a proxy for build and test breakage
//! (building every historical commit would run the repository's code);
//! the ledger says so.
//!
//! precision = predicted files the commit also changed / predicted files
//! recall    = changed files that were predicted / other changed source files
//!
//! Only seeds with a removed or changed declaration line count (an
//! addition or a body change predicts nothing by design).
//!
//! ```text
//! SORITE_IMPACT_CORPUS=/path/to/clone SORITE_IMPACT_COMMITS=200 \
//!   cargo test -p ide-core --features testing --release \
//!   --test change_impact_corpus measure -- --ignored --nocapture
//! ```
//! The clone's working tree is checked out at each commit's parent and
//! left detached: use a throwaway clone.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::change_impact::{ImpactSource, ImpactState, SymbolChange};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

const SOURCE: &[&str] = &[
    "rs", "py", "ts", "tsx", "js", "jsx", "java", "kt", "cs", "c", "cc", "cpp", "h", "hpp", "go",
];
/// Seeds analysed per commit, at most.
const SEEDS: usize = 3;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn is_source(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SOURCE.contains(&e))
}

#[test]
#[ignore = "corpus measurement: needs SORITE_IMPACT_CORPUS"]
fn measure() {
    let Ok(repo) = std::env::var("SORITE_IMPACT_CORPUS") else {
        eprintln!("SORITE_IMPACT_CORPUS is not set");
        return;
    };
    let repo = ide_core::workspace::canonicalize(Path::new(&repo)).unwrap();
    let limit: usize = std::env::var("SORITE_IMPACT_COMMITS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let start = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    let commits: Vec<String> = git(&repo, &["rev-list", "--no-merges", "-n", "2000", &start])
        .lines()
        .map(str::to_owned)
        .collect();
    let config = tempfile::tempdir().unwrap();
    let (mut tp, mut predicted, mut actual) = (0usize, 0usize, 0usize);
    let (mut likely_tp, mut likely) = (0usize, 0usize);
    let (mut seeds_used, mut commits_used, mut empty) = (0usize, 0usize, 0usize);
    let mut times = Vec::new();
    for commit in commits {
        if commits_used >= limit {
            break;
        }
        let Ok(parent) = Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", &format!("{commit}^")])
            .output()
        else {
            continue;
        };
        if !parent.status.success() {
            continue;
        }
        let parent = String::from_utf8_lossy(&parent.stdout).trim().to_owned();
        let files: Vec<String> = git(
            &repo,
            &["diff", "--name-only", "--diff-filter=M", &parent, &commit],
        )
        .lines()
        .filter(|f| is_source(f))
        .map(str::to_owned)
        .collect();
        if files.len() < 2 || files.len() > 30 {
            continue;
        }
        git(&repo, &["checkout", "-q", "--detach", &parent]);
        let mut options = IdeOptions::new(ConfigPaths::at(config.path().to_path_buf()));
        options.watch.native = false;
        let mut ide = Ide::new(options);
        ide.open_workspace(&repo).unwrap();
        ide.request_projects().ok();
        ide.set_setting(
            "experiments.change_impact",
            &ide_core::settings_catalogue::SettingScope::Application,
            serde_json::json!(true),
        )
        .unwrap();
        let wait = |ide: &mut Ide, done: &dyn Fn(&Ide) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(120);
            while !done(ide) && Instant::now() < deadline {
                ide.poll(Instant::now());
                ide.wait_for_background(Duration::from_millis(10));
            }
        };
        ide.vcs_activate();
        wait(&mut ide, &|ide| {
            matches!(ide.projects(), ide_core::ProjectsState::Ready(_))
                && !ide.vcs_repositories().is_empty()
        });
        let mut used = false;
        for seed in files.iter().take(SEEDS) {
            let seed_path = repo.join(seed);
            let began = Instant::now();
            if let Err(e) = ide.request_change_impact(ImpactSource::Revision {
                repo: repo.clone(),
                revision: commit.clone(),
                paths: vec![seed_path.clone()],
            }) {
                eprintln!("{commit}: {e}");
                continue;
            }
            wait(&mut ide, &|ide| {
                !matches!(
                    ide.change_impact().map(|v| &v.state),
                    Some(ImpactState::Computing)
                )
            });
            let report = match ide.change_impact().map(|v| v.state.clone()) {
                Some(ImpactState::Ready(report)) => report,
                other => {
                    eprintln!("{commit}: {other:?}");
                    continue;
                }
            };
            times.push(began.elapsed());
            let interface = report
                .symbols
                .iter()
                .any(|s| matches!(s.change, SymbolChange::Removed | SymbolChange::Signature));
            if !interface {
                continue;
            }
            let pred: BTreeSet<PathBuf> =
                report.dependents.iter().map(|d| d.path.clone()).collect();
            let act: BTreeSet<PathBuf> = files
                .iter()
                .filter(|f| *f != seed)
                .map(|f| repo.join(f))
                .collect();
            if pred.is_empty() {
                empty += 1;
            }
            tp += pred.intersection(&act).count();
            predicted += pred.len();
            for d in report
                .dependents
                .iter()
                .filter(|d| d.confidence.is_likely())
            {
                likely += 1;
                likely_tp += usize::from(act.contains(&d.path));
            }
            actual += act.len();
            seeds_used += 1;
            used = true;
        }
        if used {
            commits_used += 1;
        }
    }
    git(&repo, &["checkout", "-q", "--detach", &start]);
    times.sort();
    let pct = |a: usize, b: usize| {
        if b == 0 {
            0.0
        } else {
            100.0 * a as f64 / b as f64
        }
    };
    let median = times.get(times.len() / 2).copied().unwrap_or_default();
    let max = times.last().copied().unwrap_or_default();
    println!(
        "impact corpus {}: {commits_used} commits, {seeds_used} seeds ({empty} predicted nothing); predicted {predicted}, co-changed {actual}, both {tp}; precision {:.1}%, recall {:.1}%; analysis median {median:?}, max {max:?}",
        repo.display(),
        pct(tp, predicted),
        pct(tp, actual)
    );
    println!(
        "  likely files alone: predicted {likely}, both {likely_tp}; precision {:.1}%, recall {:.1}%",
        pct(likely_tp, likely),
        pct(likely_tp, actual)
    );
}
