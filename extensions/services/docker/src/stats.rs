//! What containers use, while somebody looks: one `docker container stats`
//! for each connection, whatever is on screen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_contracts::services::{ConnectionContext, ExecOutput, ExecRequest, LineSink, SampleSink};
use ide_contracts::{CallContext, CancelToken, ContractError, NodeId, ProgramCall, Sample};
use serde::Deserialize;

use crate::tree::{Reading, Target, members};

/// `.Container` is what was asked for, also once the container is gone.
const FORMAT: &str = concat!(
    r#"{"id":{{json .Container}},"cpu":{{json .CPUPerc}},"memory":{{json .MemUsage}},"#,
    r#""network":{{json .NetIO}},"disk":{{json .BlockIO}},"processes":{{json .PIDs}}}"#,
);
/// Docker writes every round twice, half a second apart.
const ROUND: Duration = Duration::from_millis(900);
/// How often to look whether something changed that decides who is measured.
const LOOK: Duration = Duration::from_secs(1);
/// Their ids become arguments, which have a limit.
const MAX_MEASURED: usize = 300;
/// Lines of Docker's own kept to say why it ended.
const MAX_WORDS: usize = 5;

/// One container as Docker writes it, for people.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Line {
    id: String,
    cpu: String,
    memory: String,
    network: String,
    disk: String,
    processes: String,
}

/// `1.137MiB` and `9.6kB`. `--` is not an amount: nobody measured it.
fn amount(text: &str) -> Option<f64> {
    let text = text.trim();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let number: f64 = number.parse().ok()?;
    let (base, letter) = match unit.strip_suffix("iB") {
        Some(letter) => (1024_f64, letter),
        None => (1000_f64, unit.strip_suffix('B').unwrap_or(unit)),
    };
    let power = match letter {
        "" | "%" => 0,
        "k" | "K" => 1,
        "M" => 2,
        "G" => 3,
        "T" => 4,
        "P" => 5,
        _ => return None,
    };
    Some(number * base.powi(power))
}

impl Line {
    /// The declared metrics, by their ids.
    fn values(&self) -> [(&'static str, Option<f64>); 7] {
        let halves = |text: &str| {
            let (first, second) = text.split_once('/').unwrap_or((text, ""));
            (amount(first), amount(second))
        };
        let (received, sent) = halves(&self.network);
        let (read, written) = halves(&self.disk);
        [
            ("cpu", amount(&self.cpu)),
            ("memory", halves(&self.memory).0),
            ("received", received),
            ("sent", sent),
            ("read", read),
            ("written", written),
            ("processes", amount(&self.processes)),
        ]
    }
}

/// The resources on screen, each with the containers it stands for.
type Shown = Vec<(NodeId, BTreeSet<String>)>;

/// Puts lines together to rounds, and rounds to samples.
struct Rounds {
    shown: Arc<Shown>,
    containers: usize,
    round: BTreeMap<String, Line>,
    reported: Option<Instant>,
}

impl Rounds {
    fn new(shown: Arc<Shown>, containers: usize) -> Self {
        Self {
            shown,
            containers,
            round: BTreeMap::new(),
            reported: None,
        }
    }

    /// The samples, when this line ends a round that counts.
    fn add(&mut self, line: Line, now: Instant) -> Option<Vec<Sample>> {
        let mut ended = None;
        if self.round.contains_key(&line.id) {
            // One was missing from the last round.
            ended = self.end(now);
        }
        self.round.insert(line.id.clone(), line);
        if self.round.len() >= self.containers {
            ended = self.end(now).or(ended);
        }
        ended
    }

    fn end(&mut self, now: Instant) -> Option<Vec<Sample>> {
        let round = std::mem::take(&mut self.round);
        if self.reported.is_some_and(|at| now - at < ROUND) {
            return None;
        }
        let first = self.reported.replace(now).is_none();
        let mut out = Vec::new();
        for (node, of) in &*self.shown {
            let mut sums: BTreeMap<&str, f64> = BTreeMap::new();
            for line in of.iter().filter_map(|id| round.get(id)) {
                for (metric, value) in line.values() {
                    let Some(value) = value else { continue };
                    *sums.entry(metric).or_default() += value;
                }
            }
            // Processor time needs two readings. Docker writes 0 before.
            if first && sums.get("cpu").is_some_and(|v| *v == 0.0) {
                sums.remove("cpu");
            }
            out.extend(sums.into_iter().map(|(metric, value)| Sample {
                node: node.clone(),
                metric: metric.into(),
                value,
            }));
        }
        Some(out)
    }
}

/// Which containers each resource stands for now.
fn shown(to: &ConnectionContext, nodes: &[NodeId]) -> Result<Shown, ContractError> {
    let mut projects = BTreeMap::new();
    let mut out = Shown::new();
    for node in nodes {
        let ids = match Target::of(node) {
            Some(Target::Container(id)) => [id.to_owned()].into(),
            Some(Target::Project(project) | Target::Service(project, _)) => {
                if !projects.contains_key(project) {
                    projects.insert(project, members(to, project)?);
                }
                let service = match Target::of(node) {
                    Some(Target::Service(_, service)) => Some(service),
                    _ => None,
                };
                projects[project]
                    .iter()
                    .filter(|c| service.is_none_or(|s| c.service == s))
                    .map(|c| c.id.clone())
                    .collect()
            }
            _ => return Err(ContractError::Unsupported),
        };
        out.push((node.clone(), ids));
    }
    Ok(out)
}

/// Measure these until nobody looks any more. A stopped container stays in
/// the list, so only one that is made or removed asks for a new program.
pub fn sample(
    cx: &CallContext,
    to: &ConnectionContext,
    reading: &Reading,
    nodes: &[NodeId],
    samples: &SampleSink,
) -> Result<(), ContractError> {
    let (wake, woken) = channel();
    cx.cancel().on_cancel({
        let wake = wake.clone();
        move || {
            let _ = wake.send(None);
        }
    });
    let mut changes = reading.changes();
    let mut now = Arc::new(shown(to, nodes)?);
    loop {
        let ids: BTreeSet<&String> = now.iter().flat_map(|(_, ids)| ids).collect();
        if ids.len() > MAX_MEASURED {
            return Err(ContractError::Unavailable {
                reason: format!(
                    "Sorite measures at most {MAX_MEASURED} containers at once, and these are {}",
                    ids.len()
                ),
            });
        }
        let stop = CancelToken::new();
        let (next, ended) = std::thread::scope(|threads| {
            // Without a name Docker would measure every container there is.
            if !ids.is_empty() {
                let (wake, stop, now) = (wake.clone(), stop.clone(), Arc::clone(&now));
                threads.spawn(move || {
                    let ended = follow(to, now, stop, samples);
                    let _ = wake.send(Some(ended));
                });
            }
            let mut ended = None;
            let next = loop {
                match woken.recv_timeout(LOOK) {
                    Ok(Some(end)) => {
                        // Perhaps because one was removed: look once more.
                        ended = Some(end);
                        changes = u64::MAX;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                        break Err(ContractError::Cancelled);
                    }
                }
                let seen = reading.changes();
                if seen == changes {
                    continue;
                }
                match shown(to, nodes) {
                    Ok(next) => {
                        changes = seen;
                        if next != *now || ended.is_some() {
                            break Ok(next);
                        }
                    }
                    Err(err) if ended.is_some() => break Err(err),
                    // Asked again at the next look; what runs goes on.
                    Err(_) => {}
                }
            };
            stop.cancel();
            (next, ended)
        });
        let next = next?;
        match ended {
            Some(ended) if next == *now => return ended,
            Some(_) => {}
            // Its end was told while it was being stopped.
            None => while woken.try_recv().is_ok_and(|end| end.is_some()) {},
        }
        if cx.cancel().is_cancelled() {
            return Err(ContractError::Cancelled);
        }
        now = Arc::new(next);
    }
}

fn follow(
    to: &ConnectionContext,
    shown: Arc<Shown>,
    stop: CancelToken,
    samples: &SampleSink,
) -> Result<(), ContractError> {
    let ids: BTreeSet<String> = shown.iter().flat_map(|(_, ids)| ids.clone()).collect();
    let words: Arc<Mutex<Vec<String>>> = Arc::default();
    let rounds = Mutex::new(Rounds::new(shown, ids.len()));
    // A line is read here and never kept.
    let lines = LineSink::new(Arc::new(|| {}), {
        let (samples, words) = (samples.clone(), Arc::clone(&words));
        Box::new(move |line| {
            // Between codes that move the cursor of a terminal.
            let record = line
                .find('{')
                .zip(line.rfind('}'))
                .and_then(|(from, to)| serde_json::from_str::<Line>(line.get(from..=to)?).ok());
            match record {
                Some(record) => {
                    let mut rounds = rounds.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(round) = rounds.add(record, Instant::now()) {
                        samples.report(round);
                    }
                }
                None if line.contains('\u{1b}') || line.trim().is_empty() => {}
                None => {
                    let mut words = words.lock().unwrap_or_else(|p| p.into_inner());
                    if words.len() == MAX_WORDS {
                        words.remove(0);
                    }
                    words.push(line.trim().to_owned());
                }
            }
            None
        })
    });
    let args = ["--format".to_owned(), FORMAT.to_owned()]
        .into_iter()
        .chain(ids);
    let end = to.program.run(ExecRequest {
        output: ExecOutput::Lines(lines),
        stop: Some(stop),
        ..ExecRequest::new(ProgramCall::new("stats", args))
    })?;
    if end.code == Some(0) {
        return Ok(());
    }
    let words = words.lock().unwrap_or_else(|p| p.into_inner());
    Err(crate::inspect::said("Docker could not measure it", &words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_read_as_docker_writes_them() {
        for (text, want) in [
            ("0B", Some(0.0)),
            ("796KiB", Some(815_104.0)),
            ("1.5GiB", Some(1_610_612_736.0)),
            ("9.6kB", Some(9_600.0)),
            (" 1.2MB", Some(1_200_000.0)),
            ("100.56%", Some(100.56)),
            ("17", Some(17.0)),
            ("--", None),
            ("", None),
            ("3XB", None),
        ] {
            let got = amount(text);
            assert!(
                got.zip(want).is_some_and(|(a, b)| (a - b).abs() < 0.001) || got == want,
                "{text}: {got:?}"
            );
        }
    }

    fn line(id: &str, cpu: &str, memory: &str) -> Line {
        Line {
            id: id.into(),
            cpu: cpu.into(),
            memory: format!("{memory} / 15.71GiB"),
            network: "1kB / 2kB".into(),
            disk: "-- / --".into(),
            processes: "2".into(),
        }
    }

    fn value(samples: &[Sample], node: &str, metric: &str) -> Option<f64> {
        let found = |s: &&Sample| s.node.as_str() == node && s.metric == metric;
        samples.iter().find(found).map(|s| s.value)
    }

    #[test]
    fn a_round_is_told_once_a_second_with_the_sum_of_a_service() {
        let node = |id: &str| NodeId::parse(id).unwrap();
        let shown = vec![
            (node("s:4:shopweb"), ["a".to_owned(), "b".to_owned()].into()),
            (node("m:a"), ["a".to_owned()].into()),
        ];
        let mut rounds = Rounds::new(Arc::new(shown), 2);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(rounds.add(line("a", "0.00%", "1KiB"), at(0)).is_none());
        let got = rounds.add(line("b", "0.00%", "2KiB"), at(0)).unwrap();
        assert_eq!(value(&got, "s:4:shopweb", "memory"), Some(3072.0));
        assert_eq!(value(&got, "m:a", "memory"), Some(1024.0));
        assert_eq!(value(&got, "s:4:shopweb", "sent"), Some(4000.0));
        assert_eq!(value(&got, "m:a", "read"), None, "not known is not 0");
        assert_eq!(value(&got, "m:a", "cpu"), None, "there was one reading");
        // The same figures again.
        assert!(rounds.add(line("a", "0.00%", "1KiB"), at(500)).is_none());
        assert!(rounds.add(line("b", "0.00%", "2KiB"), at(500)).is_none());
        assert!(rounds.add(line("a", "0.00%", "1KiB"), at(1000)).is_none());
        let got = rounds.add(line("b", "150.00%", "2KiB"), at(1000)).unwrap();
        assert_eq!(value(&got, "s:4:shopweb", "cpu"), Some(150.0));
        assert_eq!(value(&got, "m:a", "cpu"), Some(0.0));
        // One is missing: what is there is told with the next round.
        assert!(rounds.add(line("a", "1.00%", "1KiB"), at(2000)).is_none());
        let got = rounds.add(line("a", "1.00%", "1KiB"), at(3000)).unwrap();
        assert_eq!(value(&got, "s:4:shopweb", "memory"), Some(1024.0));
        // Gone: nothing is said about it.
        rounds.add(line("a", "--", "--"), at(4000));
        rounds.add(line("b", "--", "--"), at(4000));
        rounds.add(line("a", "--", "--"), at(5000));
        let got = rounds.add(line("b", "--", "--"), at(5000)).unwrap();
        assert_eq!(value(&got, "s:4:shopweb", "memory"), None);
    }
}
