//! `cargo build --timings`: an HTML page with the units of the build as JSON
//! in a script. Cargo does not promise the form of that page, so each part
//! that is missing is named and the rest is still read. The page itself is
//! never shown or run.
//!
//! The page does not say why a unit was built again. `cargo build -v`
//! prints that; [`reasons`] reads it from the output of the same build.

use serde_json::Value;

use crate::{Level, MAX_LISTED, MAX_STEPS, Reason, Report, Step, Tool, Why, most_at_once};

/// The line that Cargo prints with the place of the page.
const SAVED: &str = "Timing report saved to ";

/// Whether `text` can be such a page.
pub fn is_report(text: &str) -> bool {
    text.contains("const UNIT_DATA = ") && text.contains("Cargo Build Timings")
}

/// Read a page.
///
/// # Errors
///
/// What is wrong with it, in a sentence.
pub fn read(html: &str) -> Result<Report, String> {
    if !is_report(html) {
        return Err("This is not a page that `cargo build --timings` made.".into());
    }
    let units = data(html, "UNIT_DATA").ok_or("The units in this page cannot be read.")?;
    let units = units
        .as_array()
        .ok_or("The units in this page are missing.")?;
    if units.len() > MAX_STEPS {
        return Err(format!("This build has more than {MAX_STEPS} units."));
    }
    let mut notes = Vec::new();
    // Units that were up to date are in the page too, without a time. So can
    // be one that was very fast, and then nothing is left out.
    let fresh = cell(html, "Fresh units:").and_then(|v| v.trim().parse::<usize>().ok());
    let timeless = |u: &&Value| u["duration"].as_f64().is_none_or(|t| t <= 0.0);
    let known = fresh == Some(units.iter().filter(timeless).count());
    let units: Vec<&Value> = units.iter().filter(|u| !(known && timeless(u))).collect();
    // Cargo numbers the units itself, and the numbers are not the order.
    let number = |v: &Value| v.as_u64();
    let place: std::collections::HashMap<u64, u32> = (0_u32..)
        .zip(&units)
        .filter_map(|(at, u)| Some((number(&u["i"])?, at)))
        .collect();
    let mut steps: Vec<Step> = units.iter().map(|u| unit(u)).collect();
    let mut edges = false;
    for (at, unit) in (0_u32..).zip(&units) {
        for (field, first_part) in [("unblocked_units", false), ("unblocked_rmeta_units", true)] {
            let Some(next) = unit[field].as_array() else {
                continue;
            };
            edges = true;
            for next in next.iter().filter_map(number) {
                if let Some(next) = place.get(&next).filter(|n| **n != at) {
                    steps[*next as usize].after = Some((at, first_part));
                }
            }
        }
    }
    let end = (steps.iter().map(|s| s.start + s.time)).fold(0.0, f64::max);
    let work = steps.iter().map(|s| s.time).sum();
    let most = most_at_once(steps.iter().map(|s| (s.start, s.start + s.time)));
    let cell = |name: &str| cell(html, name);
    let count = |name: &str| cell(name).and_then(|v| v.trim().parse::<usize>().ok());
    // "0.1s", and "75.3s (1m 15.3s)" for a longer one.
    let wall = cell("Total time:").and_then(|v| {
        let text = v.split_whitespace().next()?.strip_suffix('s')?.to_owned();
        text.parse::<f64>().ok()
    });
    // Cargo's own count is right where its rounded times are not.
    let most = (cell("Max concurrency:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap_or(most);
    let allowed = cell("Max concurrency:").and_then(|v| {
        let jobs = v.split("jobs=").nth(1)?;
        let digits: String = jobs.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    let mut kind = Vec::new();
    if let Some(profile) = cell("Profile:") {
        kind.push(("Profile", profile));
    }
    if let Some(rustc) = cell("rustc:") {
        let mut lines = rustc.lines().map(str::trim);
        if let Some(version) = lines.next().filter(|v| !v.is_empty()) {
            kind.push(("Compiler", version.to_owned()));
        }
        if let Some(target) = lines.find_map(|l| l.strip_prefix("Target:")) {
            kind.push(("Target", target.trim().to_owned()));
        }
    }
    if fresh.is_none() || wall.is_none() {
        notes.push(
            "This page is written in another way than Sorite knows. What it does not show here \
             could not be read."
                .into(),
        );
    }
    let chain = edges.then(|| chain(&steps));
    if chain.is_none() {
        notes.push("This page does not say which unit waited for which.".into());
    }
    let title = cell("Targets:").map_or_else(
        || "Cargo build".to_owned(),
        |t| {
            let mut names: Vec<&str> = t.lines().filter_map(|l| l.split(" (").next()).collect();
            names.retain(|n| !n.trim().is_empty());
            let more = names.len().saturating_sub(3);
            names.truncate(3);
            let names = names.join(", ");
            match more {
                0 => names,
                n => format!("{names} and {n} more"),
            }
        },
    );
    Ok(Report {
        tool: Tool::Cargo,
        title,
        kind,
        began: cell("Build start:"),
        // Cargo rounds its total to a tenth of a second.
        wall: wall.map_or(end, |w| if (w - end).abs() <= 0.1 { end } else { w }),
        work,
        most,
        allowed,
        // The page is also written when a unit failed, and does not say so.
        ok: None,
        fresh,
        ran: count("Dirty units:").unwrap_or(steps.len()),
        levels: vec![Level::Unit; steps.len()],
        steps,
        chain,
        reasons: None,
        findings: Vec::new(),
        notes,
    })
}

fn unit(unit: &Value) -> Step {
    let text = |name: &str| unit[name].as_str().unwrap_or("").trim().to_owned();
    let time = |value: &Value| {
        let time = value.as_f64().unwrap_or(0.0);
        if time.is_finite() { time.max(0.0) } else { 0.0 }
    };
    let (version, target) = (text("version"), text("target"));
    let mut detail = version;
    if !target.is_empty() {
        detail.push_str(if detail.is_empty() { "" } else { ", " });
        detail.push_str(&target.replace('"', ""));
    }
    let took = time(&unit["duration"]);
    // Two names of the same time: before Cargo 1.93 and since.
    let first = (unit["sections"].as_array())
        .and_then(|s| s.iter().find(|s| s[0] == "frontend"))
        .map(|s| time(&s[1]["end"]))
        .or_else(|| {
            unit["rmeta_time"]
                .as_f64()
                .map(|_| time(&unit["rmeta_time"]))
        });
    Step {
        name: text("name"),
        detail,
        start: time(&unit["start"]),
        time: took,
        own: took,
        useful: first.filter(|t| *t <= took),
        ..Step::default()
    }
}

/// From the unit that ended last, back over what each one waited for.
fn chain(steps: &[Step]) -> Vec<u32> {
    let end = |s: &Step| s.start + s.time;
    let last = (0_u32..)
        .zip(steps)
        .max_by(|a, b| end(a.1).total_cmp(&end(b.1)));
    let mut chain = Vec::new();
    let mut seen = vec![false; steps.len()];
    let mut next = last.map(|(at, _)| at);
    while let Some(at) = next {
        // A page that was changed by hand could go in a circle.
        if std::mem::replace(&mut seen[at as usize], true) {
            break;
        }
        chain.push(at);
        next = steps[at as usize].after.map(|(before, _)| before);
    }
    chain.reverse();
    chain
}

/// The JSON after `const NAME = `.
fn data(html: &str, name: &str) -> Option<Value> {
    let start = format!("const {name} = ");
    let text = &html[html.find(&start)? + start.len()..];
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    values.next()?.ok()
}

/// The cell beside `<td>name</td>`, without its tags. `<br>` is a line end.
fn cell(html: &str, name: &str) -> Option<String> {
    let start = format!("<td>{name}</td><td>");
    let text = &html[html.find(&start)? + start.len()..];
    let text = &text[..text.find("</td>")?];
    let text = text.replace("<br>", "\n");
    let mut plain = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    let plain = plain.replace("&lt;", "<").replace("&gt;", ">");
    let plain = plain.replace("&quot;", "\"").replace("&amp;", "&");
    Some(plain.trim().to_owned()).filter(|p| !p.is_empty())
}

/// Where the page is, from the output of `cargo build --timings`.
pub fn saved_to(output: &str) -> Option<&str> {
    let line = output.lines().rev().find(|l| l.contains(SAVED))?;
    Some(line.split(SAVED).nth(1)?.trim()).filter(|p| !p.is_empty())
}

/// The reasons that `cargo build -v` printed.
pub fn reasons(output: &str) -> Vec<Reason> {
    let lines = output.lines().filter_map(|line| {
        let rest = line.trim_start().strip_prefix("Dirty ")?;
        let (step, why) = rest.split_once("): ")?;
        // `name v1.0.0 (/its/folder`
        let step = step.split(" (").next()?.trim();
        Some(reason(step, why.trim()))
    });
    lines.take(MAX_LISTED).collect()
}

fn reason(step: &str, why: &str) -> Reason {
    let quoted = || why.split('`').nth(1).map(str::to_owned);
    let (why, file) = if why.starts_with("the file `") && why.contains("` has changed") {
        (Why::Newer { output: None }, quoted())
    } else if why.starts_with("the file `") && why.contains("` is missing") {
        (Why::Missing, quoted())
    } else if let (true, Some(name)) = (why.ends_with("was rebuilt"), quoted()) {
        (Why::Needs(name), None)
    } else {
        (Why::Said(why.to_owned()), None)
    };
    Reason {
        step: step.to_owned(),
        project: None,
        why,
        file,
    }
}
