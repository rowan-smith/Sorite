//! Benchmark results from established frameworks, with what they ran
//! under, and comparisons that refuse unequal runs.
//!
//! - **Google Benchmark** JSON (`--benchmark_format=json` or
//!   `--benchmark_out`): `context` (host, CPUs, library build type) and
//!   `benchmarks` (time per iteration, aggregates).
//! - **pytest-benchmark** JSON (`--benchmark-json`): `machine_info`,
//!   `commit_info` and per-benchmark `stats` in seconds.
//! - **Criterion** `estimates.json` (`target/criterion/<id>/new/`): mean,
//!   median and standard deviation in nanoseconds; the benchmark id comes
//!   from the folder and the environment from the caller.
//!
//! Two runs compare only when the framework, the workload and the
//! environment and configuration keys both name agree; otherwise the
//! comparison is refused with every difference listed, so a faster
//! machine or a debug build never reads as a speed-up.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Incomparable, MAX_CAPTURE_BYTES, ReadError, err};

/// Most results kept from one run.
pub const MAX_RESULTS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Framework {
    GoogleBenchmark,
    PytestBenchmark,
    Criterion,
}

impl Framework {
    pub fn label(self) -> &'static str {
        match self {
            Framework::GoogleBenchmark => "Google Benchmark",
            Framework::PytestBenchmark => "pytest-benchmark",
            Framework::Criterion => "Criterion",
        }
    }
}

/// One benchmark's timing, in nanoseconds per iteration.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchResult {
    pub name: String,
    pub mean_ns: f64,
    pub median_ns: Option<f64>,
    pub stddev_ns: Option<f64>,
    /// Iterations or rounds measured, when reported.
    pub samples: Option<u64>,
}

/// What a run ran under. Keys are the framework's own (`host_name`,
/// `num_cpus`, `library_build_type`, `python_version`, …).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    /// What was measured: the benchmark target or suite, as the caller
    /// names it (a run configuration, a test file).
    pub workload: String,
    pub environment: BTreeMap<String, String>,
    pub config: BTreeMap<String, String>,
}

/// One run of a suite.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkRun {
    pub framework: Framework,
    pub results: Vec<BenchResult>,
    pub metadata: Metadata,
    /// Results a bound dropped.
    pub dropped: usize,
}

fn text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(crate::clip(s)),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn scalars(
    map: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> BTreeMap<String, String> {
    keys.iter()
        .filter_map(|k| map.get(*k).and_then(text).map(|v| ((*k).to_owned(), v)))
        .collect()
}

fn check_size(bytes: &[u8]) -> Result<&str, ReadError> {
    if bytes.len() > MAX_CAPTURE_BYTES {
        return err("the result file is larger than the bound");
    }
    std::str::from_utf8(bytes).map_err(|_| ReadError("not UTF-8 text".into()))
}

/// Read a results file of any supported framework, telling which from its
/// content. `workload` names what ran; `criterion_id` is the benchmark id
/// for a Criterion `estimates.json` (its folder).
pub fn read(
    bytes: &[u8],
    workload: &str,
    criterion_id: Option<&str>,
) -> Result<BenchmarkRun, ReadError> {
    let text = check_size(bytes)?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| ReadError(format!("not JSON: {e}")))?;
    let obj = value
        .as_object()
        .ok_or_else(|| ReadError("not a benchmark results object".into()))?;
    let mut run = if obj.contains_key("context") && obj.contains_key("benchmarks") {
        google(obj)?
    } else if obj.contains_key("machine_info") && obj.contains_key("benchmarks") {
        pytest(obj)?
    } else if obj.contains_key("mean") && obj.contains_key("median") {
        criterion(obj, criterion_id.unwrap_or("benchmark"))?
    } else {
        return err("not Google Benchmark, pytest-benchmark or Criterion results");
    };
    run.metadata.workload = crate::clip(workload);
    Ok(run)
}

fn ns(value: f64, unit: &str) -> Option<f64> {
    let scale = match unit {
        "ns" => 1.0,
        "us" => 1e3,
        "ms" => 1e6,
        "s" => 1e9,
        _ => return None,
    };
    let v = value * scale;
    v.is_finite().then_some(v)
}

fn google(obj: &serde_json::Map<String, serde_json::Value>) -> Result<BenchmarkRun, ReadError> {
    let context = obj
        .get("context")
        .and_then(|c| c.as_object())
        .ok_or_else(|| ReadError("`context` is not an object".into()))?;
    let list = obj
        .get("benchmarks")
        .and_then(|b| b.as_array())
        .ok_or_else(|| ReadError("`benchmarks` is not a list".into()))?;
    let mut results = Vec::new();
    let mut dropped = 0;
    // Aggregates (mean, median, stddev of repetitions) when present;
    // otherwise each iteration entry.
    let mut aggregates: BTreeMap<String, BenchResult> = BTreeMap::new();
    for b in list {
        let Some(b) = b.as_object() else { continue };
        let name = b
            .get("run_name")
            .or_else(|| b.get("name"))
            .and_then(text)
            .unwrap_or_default();
        let unit = b.get("time_unit").and_then(|u| u.as_str()).unwrap_or("ns");
        let Some(time) = b
            .get("real_time")
            .and_then(|t| t.as_f64())
            .and_then(|t| ns(t, unit))
        else {
            continue;
        };
        let iterations = b.get("iterations").and_then(|i| i.as_u64());
        match b.get("aggregate_name").and_then(|a| a.as_str()) {
            Some(kind) => {
                let entry = aggregates.entry(name.clone()).or_insert(BenchResult {
                    name,
                    mean_ns: f64::NAN,
                    median_ns: None,
                    stddev_ns: None,
                    samples: None,
                });
                match kind {
                    "mean" => entry.mean_ns = time,
                    "median" => entry.median_ns = Some(time),
                    "stddev" => entry.stddev_ns = Some(time),
                    _ => {}
                }
            }
            None if b.get("run_type").and_then(|r| r.as_str()) != Some("aggregate") => {
                if results.len() >= MAX_RESULTS {
                    dropped += 1;
                    continue;
                }
                results.push(BenchResult {
                    name,
                    mean_ns: time,
                    median_ns: None,
                    stddev_ns: None,
                    samples: iterations,
                });
            }
            None => {}
        }
    }
    if !aggregates.is_empty() {
        results.retain(|r| !aggregates.contains_key(&r.name));
        results.extend(aggregates.into_values().filter(|a| a.mean_ns.is_finite()));
    }
    if results.is_empty() {
        return err("no benchmark has a time");
    }
    Ok(BenchmarkRun {
        framework: crate::bench::Framework::GoogleBenchmark,
        results,
        metadata: Metadata {
            workload: String::new(),
            environment: scalars(
                context,
                &[
                    "host_name",
                    "num_cpus",
                    "mhz_per_cpu",
                    "cpu_scaling_enabled",
                    "executable",
                ],
            ),
            config: scalars(context, &["library_build_type", "library_version"]),
        },
        dropped,
    })
}

fn pytest(obj: &serde_json::Map<String, serde_json::Value>) -> Result<BenchmarkRun, ReadError> {
    let machine = obj
        .get("machine_info")
        .and_then(|m| m.as_object())
        .ok_or_else(|| ReadError("`machine_info` is not an object".into()))?;
    let list = obj
        .get("benchmarks")
        .and_then(|b| b.as_array())
        .ok_or_else(|| ReadError("`benchmarks` is not a list".into()))?;
    let mut environment = scalars(
        machine,
        &[
            "node",
            "processor",
            "machine",
            "python_implementation",
            "python_version",
            "system",
            "release",
        ],
    );
    if let Some(cpu) = machine.get("cpu").and_then(|c| c.as_object()) {
        if let Some(brand) = cpu.get("brand_raw").and_then(text) {
            environment.insert("cpu".into(), brand);
        }
        if let Some(count) = cpu.get("count").and_then(text) {
            environment.insert("cpu_count".into(), count);
        }
    }
    let mut results = Vec::new();
    let mut dropped = 0;
    for b in list {
        let Some(b) = b.as_object() else { continue };
        let Some(stats) = b.get("stats").and_then(|s| s.as_object()) else {
            continue;
        };
        let Some(mean) = stats
            .get("mean")
            .and_then(|m| m.as_f64())
            .and_then(|m| ns(m, "s"))
        else {
            continue;
        };
        if results.len() >= MAX_RESULTS {
            dropped += 1;
            continue;
        }
        results.push(BenchResult {
            name: b
                .get("fullname")
                .or_else(|| b.get("name"))
                .and_then(text)
                .unwrap_or_default(),
            mean_ns: mean,
            median_ns: stats
                .get("median")
                .and_then(|m| m.as_f64())
                .and_then(|m| ns(m, "s")),
            stddev_ns: stats
                .get("stddev")
                .and_then(|m| m.as_f64())
                .and_then(|m| ns(m, "s")),
            samples: stats.get("rounds").and_then(|r| r.as_u64()),
        });
    }
    if results.is_empty() {
        return err("no benchmark has statistics");
    }
    let mut config = BTreeMap::new();
    if let Some(commit) = obj.get("commit_info").and_then(|c| c.as_object()) {
        // The commit is shown, not compared: comparing commits is the
        // point. Whether the tree was dirty is part of the configuration.
        if let Some(dirty) = commit.get("dirty").and_then(text) {
            config.insert("dirty".into(), dirty);
        }
    }
    Ok(BenchmarkRun {
        framework: Framework::PytestBenchmark,
        results,
        metadata: Metadata {
            workload: String::new(),
            environment,
            config,
        },
        dropped,
    })
}

#[derive(Deserialize)]
struct Estimate {
    point_estimate: f64,
}

#[derive(Deserialize)]
struct Estimates {
    mean: Estimate,
    median: Estimate,
    #[serde(default)]
    std_dev: Option<Estimate>,
}

fn criterion(
    obj: &serde_json::Map<String, serde_json::Value>,
    id: &str,
) -> Result<BenchmarkRun, ReadError> {
    let e: Estimates = serde_json::from_value(serde_json::Value::Object(obj.clone()))
        .map_err(|e| ReadError(format!("not Criterion estimates: {e}")))?;
    if !e.mean.point_estimate.is_finite() {
        return err("the mean is not a number");
    }
    Ok(BenchmarkRun {
        framework: Framework::Criterion,
        results: vec![BenchResult {
            name: crate::clip(id),
            mean_ns: e.mean.point_estimate,
            median_ns: Some(e.median.point_estimate),
            stddev_ns: e.std_dev.map(|s| s.point_estimate),
            samples: None,
        }],
        metadata: Metadata::default(),
        dropped: 0,
    })
}

/// One benchmark in two runs.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchDelta {
    pub name: String,
    pub before_ns: f64,
    pub after_ns: f64,
    /// `after / before - 1`: negative is faster.
    pub change: f64,
    /// The difference is within one standard deviation of either run
    /// (when both report it): not distinguishable from noise.
    pub within_noise: bool,
}

/// Compare two runs benchmark by benchmark. Refused, with every
/// difference listed, when the framework, workload, environment or
/// configuration differ; benchmarks in only one run are left out.
pub fn compare(
    before: &BenchmarkRun,
    after: &BenchmarkRun,
) -> Result<Vec<BenchDelta>, Incomparable> {
    let mut why = Vec::new();
    if before.framework != after.framework {
        why.push(format!(
            "frameworks differ: {} and {}",
            before.framework.label(),
            after.framework.label()
        ));
    }
    if before.metadata.workload != after.metadata.workload {
        why.push(format!(
            "workloads differ: `{}` and `{}`",
            before.metadata.workload, after.metadata.workload
        ));
    }
    for (what, a, b) in [
        (
            "environment",
            &before.metadata.environment,
            &after.metadata.environment,
        ),
        (
            "configuration",
            &before.metadata.config,
            &after.metadata.config,
        ),
    ] {
        let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            match (a.get(k), b.get(k)) {
                (Some(x), Some(y)) if x == y => {}
                (x, y) => why.push(format!(
                    "{what} `{k}` differs: {} and {}",
                    x.map_or("not recorded", String::as_str),
                    y.map_or("not recorded", String::as_str)
                )),
            }
        }
    }
    if !why.is_empty() {
        return Err(Incomparable(why));
    }
    let mut out = Vec::new();
    for a in &before.results {
        let Some(b) = after.results.iter().find(|b| b.name == a.name) else {
            continue;
        };
        if a.mean_ns <= 0.0 {
            continue;
        }
        let diff = (b.mean_ns - a.mean_ns).abs();
        let noise = a.stddev_ns.zip(b.stddev_ns).map(|(x, y)| x.max(y));
        out.push(BenchDelta {
            name: a.name.clone(),
            before_ns: a.mean_ns,
            after_ns: b.mean_ns,
            change: b.mean_ns / a.mean_ns - 1.0,
            within_noise: noise.is_some_and(|n| diff <= n),
        });
    }
    if out.is_empty() {
        return Err(Incomparable(vec!["no benchmark is in both runs".into()]));
    }
    Ok(out)
}
