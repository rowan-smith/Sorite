//! Stands in for the Docker CLI in tests, on every system. It behaves as
//! the files beside it say, because Sorite gives a program a clean
//! environment:
//!
//! - `<command>.out`, `<command>.err` and `<command>.code`: the answer to
//!   `version`, `info`, `context`, `container`, `image`, `volume` or
//!   `network`.
//! - `<command>.late`: while it exists, the answer that was read is held
//!   back, and `<command>.read` says that it was.
//! - `container-<word>.out` and so on: the same for `container start`,
//!   `container inspect` and the others, and for `volume inspect` and
//!   `image inspect`, but not for `ls`.
//!   Without files they say nothing and end well.
//! - `container-<word>.then`: becomes `container.out`, as if the engine had
//!   done it.
//! - `container-<word>.hold`: while it exists, the command does not end,
//!   though it has been done.
//! - `shells`: the shells of every container, one on each line. `container
//!   exec` starts one of them: without a terminal it ends at once, with one
//!   it says who it is and answers each line until `exit`.
//! - `logs.out` and `logs.err`: what a container writes, followed like the
//!   events until there is a file `logs.end`.
//! - `events.out`: what `events` says. It goes on with what is added to
//!   the file, until there is a file `events.end`.
//! - It is Docker Compose too: `compose-config.out`, `compose-up.out` and
//!   so on, `compose-try-up.out` with `--dry-run` and
//!   `compose-profiles.out` for `config --profiles`. `compose-up.in` is
//!   what it was given to read, and `calls` holds `set NAME=value` for the
//!   variables that direct it.
//! - `wait`: while it exists, no answer is given.
//! - `calls`: every argument list it was started with is added here, one
//!   argument on each line and an empty line after each list. The
//!   environment follows as `env NAME`.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const COMMANDS: [&str; 8] = [
    "version",
    "info",
    "context",
    "container",
    "image",
    "volume",
    "network",
    "events",
];

/// Say what is in `<name>.out` and `<name>.err`, and what is added to
/// them, until there is `<name>.end`.
fn follow(folder: &Path, name: &str) {
    let mut told = [0, 0];
    loop {
        // Looked at first, so that nothing written before it is missed.
        let ends = folder.join(format!("{name}.end")).exists();
        let outputs: [(&str, Box<dyn Write>); 2] = [
            ("out", Box::new(std::io::stdout())),
            ("err", Box::new(std::io::stderr())),
        ];
        for ((end, mut to), told) in outputs.into_iter().zip(&mut told) {
            let said = std::fs::read(folder.join(format!("{name}.{end}"))).unwrap_or_default();
            if said.len() > *told {
                let _ = to.write_all(&said[*told..]);
                let _ = to.flush();
                *told = said.len();
            }
        }
        if ends {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `container exec [options] <id> <shell>`.
fn exec(folder: &Path, args: &[String]) -> i32 {
    let (Some(shell), shells) = (
        args.last(),
        std::fs::read_to_string(folder.join("shells")).unwrap_or_default(),
    ) else {
        return 125;
    };
    if !shells.lines().any(|s| s == shell) {
        eprintln!("exec: \"{shell}\": executable file not found in $PATH");
        return 127;
    }
    if !args.iter().any(|a| a == "--tty") {
        return 0;
    }
    println!("this is {shell}");
    for line in std::io::stdin().lines() {
        match line.as_deref() {
            Ok("exit") | Err(_) => break,
            Ok(line) => println!("you said {line}"),
        }
    }
    0
}

const COMPOSE: [&str; 7] = ["config", "up", "down", "start", "stop", "restart", "logs"];

/// The name of what Compose was asked for, if this is Compose now.
fn compose(args: &[String]) -> Option<String> {
    let has = |a: &str| args.iter().any(|x| x == a);
    if !has("--progress=json") && !has("--ansi=never") {
        return None;
    }
    let word = args.iter().find(|a| COMPOSE.contains(&a.as_str()))?;
    Some(if has("--profiles") {
        "compose-profiles".into()
    } else if has("--dry-run") {
        format!("compose-try-{word}")
    } else {
        format!("compose-{word}")
    })
}

fn main() {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::PathBuf::from))
        .unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut said: String = args.iter().map(|a| format!("{a}\n")).collect();
    let compose = compose(&args);
    for (name, value) in std::env::vars_os() {
        let (name, value) = (name.to_string_lossy(), value.to_string_lossy());
        said += &format!("env {name}\n");
        if compose.is_some() && (name.starts_with("DOCKER_") || name.starts_with("COMPOSE_")) {
            said += &format!("set {name}={value}\n");
        }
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
    let at = args.iter().position(|a| COMMANDS.contains(&a.as_str()));
    let command = at.map_or("none", |i| args[i].as_str());
    let word = at.and_then(|i| args.get(i + 1)).map_or("", String::as_str);
    if let Some(name) = &compose
        && args.iter().any(|a| a == "--file=-")
    {
        let mut given = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut given);
        let _ = std::fs::write(folder.join(format!("{name}.in")), given);
    }
    match (command, word) {
        _ if compose.as_deref() == Some("compose-logs") => {
            follow(&folder, "compose-logs");
            std::process::exit(0);
        }
        _ if compose.is_some() => {}
        ("events", _) => {
            follow(&folder, "events");
            std::process::exit(1);
        }
        ("container", "logs") if !folder.join("container-logs.code").exists() => {
            follow(&folder, "logs");
            std::process::exit(0);
        }
        ("container", "exec") => std::process::exit(exec(&folder, &args)),
        _ => {}
    }
    let command = &if let Some(name) = compose {
        name
    } else if matches!(command, "container" | "volume" | "image") && word != "ls" {
        format!("{command}-{word}")
    } else {
        command.to_owned()
    };
    let then = folder.join(format!("{command}.then"));
    if then.exists() {
        let _ = std::fs::rename(then, folder.join("container.out"));
    }
    while folder.join(format!("{command}.hold")).exists() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let read = |end: &str| std::fs::read(folder.join(format!("{command}.{end}")));
    let answer = read("out").unwrap_or_default();
    if folder.join(format!("{command}.late")).exists() {
        let _ = std::fs::write(folder.join(format!("{command}.read")), "");
        while folder.join(format!("{command}.late")).exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let _ = std::io::stdout().write_all(&answer);
    let _ = std::io::stderr().write_all(&read("err").unwrap_or_default());
    let code = read("code")
        .ok()
        .and_then(|c| String::from_utf8_lossy(&c).trim().parse().ok());
    std::process::exit(code.unwrap_or(0));
}
