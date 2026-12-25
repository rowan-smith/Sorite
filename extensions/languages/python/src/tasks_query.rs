//! The asyncio tasks of a paused program (contract 3.42, P4-037).
//!
//! `tasks_query.py` is evaluated by debugpy in the selected frame, only
//! when the person asks: it reads what asyncio itself keeps about its
//! tasks, so everything shown is observed.

use std::path::PathBuf;

use ide_language_api::concurrency::{Task, TaskFrame, TaskQuery, Tasks};

const SCRIPT: &str = include_str!("tasks_query.py");
/// Tasks read at a time.
const MAX_TASKS: usize = 200;

pub(crate) fn query() -> TaskQuery {
    // A JSON string of ASCII text is a Python string as well.
    let script = serde_json::Value::from(SCRIPT);
    TaskQuery {
        expression: format!("(lambda n: (exec({script}, n), n['read']({MAX_TASKS}))[1])({{}})"),
        runs: "Reading tasks runs asyncio's own functions in the paused program.",
    }
}

/// The tasks in debugpy's answer, a quoted string of hexadecimal digits.
pub(crate) fn read(answer: &str) -> Result<Tasks, String> {
    let answer = answer.trim();
    if answer == "None" {
        return Err("The selected thread runs no asyncio event loop.".into());
    }
    let digits = answer.trim_matches('\'').as_bytes();
    let unreadable = || "The debugger's answer could not be read.".to_owned();
    let nibble = |d: u8| char::from(d).to_digit(16);
    let bytes: Option<Vec<u8>> = digits
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => u8::try_from(nibble(*a)? * 16 + nibble(*b)?).ok(),
            _ => None,
        })
        .collect();
    let text = String::from_utf8(bytes.ok_or_else(unreadable)?).map_err(|_| unreadable())?;

    let mut out = Tasks::default();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["T", name, current, awaits, waits_for] => out.tasks.push(Task {
                name: name.to_owned(),
                current: current == "1",
                chain: Vec::new(),
                awaits: (!awaits.is_empty()).then(|| awaits.to_owned()),
                waits_for: waits_for
                    .split_whitespace()
                    .filter_map(|p| p.parse().ok())
                    .collect(),
            }),
            ["F", line, function, file] => {
                let task = out.tasks.last_mut().ok_or_else(unreadable)?;
                let file = PathBuf::from(file);
                task.chain.push(TaskFrame {
                    function: function.to_owned(),
                    // `<string>` and the like are no files.
                    file: file.is_absolute().then_some(file),
                    line: line.parse().unwrap_or(0),
                });
            }
            ["D", dropped] => {
                out.dropped = dropped.parse().map_err(|_| unreadable())?;
                return Ok(out);
            }
            _ => return Err(unreadable()),
        }
    }
    // Without its last line the answer was cut short.
    Err(unreadable())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> String {
        let digits: String = text.bytes().map(|b| format!("{b:02x}")).collect();
        format!("'{digits}'")
    }

    #[test]
    fn an_answer_is_read_and_a_cut_one_is_refused() {
        let text = "T\tmain\t1\tFuture\t1\nF\t4\tmain\t<string>\nT\tjob\t0\t\t\nD\t3";
        let tasks = read(&hex(text)).unwrap();
        assert_eq!(tasks.dropped, 3);
        assert_eq!(tasks.tasks[0].waits_for, [1]);
        assert_eq!(tasks.tasks[0].chain[0].line, 4);
        assert_eq!(tasks.tasks[0].chain[0].file, None);
        assert_eq!(tasks.tasks[1].awaits, None);
        for cut in ["'54", "''", "'zz'", &hex("T\tmain\t1\tFuture\t1")] {
            assert!(read(cut).is_err(), "{cut}");
        }
        assert!(read("None").unwrap_err().contains("no asyncio"));
    }

    /// The script against a real Python, without a debugger.
    #[test]
    fn python_lists_its_tasks_and_what_they_wait_for() {
        let program = format!(
            "import asyncio\n\
             async def job(): await asyncio.sleep(9)\n\
             async def main():\n    \
                 a = asyncio.create_task(job(), name='a')\n    \
                 b = asyncio.create_task(wait(a), name='b')\n    \
                 await asyncio.sleep(0.01)\n    \
                 print(repr({}))\n    a.cancel()\n\
             async def wait(t): await t\n\
             asyncio.run(main())\nprint({})\n",
            query().expression,
            query().expression
        );
        let python = if cfg!(windows) { "python" } else { "python3" };
        let Ok(out) = std::process::Command::new(python)
            .args(["-I", "-c", &program])
            .output()
        else {
            eprintln!("skipped: no {python}");
            return;
        };
        if !out.status.success() && out.stdout.is_empty() && cfg!(windows) {
            eprintln!("skipped: {python} does not run");
            return;
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut lines = text.lines();
        let tasks = read(lines.next().expect("an answer")).unwrap().tasks;
        let names: Vec<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names[1..], ["a", "b"], "{tasks:?}");
        assert!(tasks[0].current && tasks[0].awaits.is_none());
        assert_eq!(tasks[1].chain[0].function, "job");
        assert_eq!(tasks[2].waits_for, [1]);
        assert!(
            read(lines.next().unwrap()).is_err(),
            "no loop runs any more"
        );
    }
}
