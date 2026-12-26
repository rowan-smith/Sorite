//! Stands in for the Docker CLI in tests, on every system. It behaves as
//! the files beside it say, because Sorite gives a program a clean
//! environment:
//!
//! - `<command>.out`, `<command>.err` and `<command>.code`: the answer to
//!   `version` or `context`.
//! - `wait`: while it exists, no answer is given.
//! - `calls`: every argument list it was started with is added here, one
//!   argument on each line and an empty line after each list. The
//!   environment follows as `env NAME`.

use std::io::Write;
use std::time::Duration;

fn main() {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::PathBuf::from))
        .unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut said: String = args.iter().map(|a| format!("{a}\n")).collect();
    for (name, _) in std::env::vars_os() {
        said += &format!("env {}\n", name.to_string_lossy());
    }
    let calls = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("calls"));
    if let Ok(mut calls) = calls {
        let _ = calls.write_all(format!("{said}\n").as_bytes());
    }
    while folder.join("wait").exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let command = args
        .iter()
        .find(|a| ["version", "context"].contains(&a.as_str()))
        .map_or("none", String::as_str);
    let read = |end: &str| std::fs::read(folder.join(format!("{command}.{end}")));
    let _ = std::io::stdout().write_all(&read("out").unwrap_or_default());
    let _ = std::io::stderr().write_all(&read("err").unwrap_or_default());
    let code = read("code")
        .ok()
        .and_then(|c| String::from_utf8_lossy(&c).trim().parse().ok());
    std::process::exit(code.unwrap_or(0));
}
