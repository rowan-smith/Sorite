//! `cli session` and `cli ask`: one Sorite instance for many separate
//! command lines.
//!
//! An agent whose client cannot use MCP runs one shell command at a time,
//! and wants to read an answer before it chooses the next question. The
//! session process starts the instance as every other mode does, keeps
//! it, and takes requests from a private folder; `ask` writes one request
//! there and prints its answer. The folder only connects two command
//! lines of the same user: calls go to Sorite through the same pipes,
//! dispatch, access checks and budgets, one at a time. There is no socket
//! or listener, and nothing here can approve, trust or share.
//!
//! | File | Written by | Holds |
//! |---|---|---|
//! | `session.lock` | session | locked while the session lives, also through a crash |
//! | `state.json` | session | workspace, limits and Sorite's tool list |
//! | `<id>.request` | ask | one call, or the request to close |
//! | `<id>.answer` | session | its outcome; `ask` removes it |
//! | `calls.jsonl` | session | every call with its time and size (evidence) |
//! | `ended.txt` | session | why it ended |

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Options;
use crate::instance::{CALL, Event, Instance, READY};
use crate::mcp::MAX_SESSION;

const LOCK: &str = "session.lock";
const STATE: &str = "state.json";
const CALLS: &str = "calls.jsonl";
const ENDED: &str = "ended.txt";
/// Largest request (Sorite takes bridge lines of 64 KiB).
const MAX_REQUEST: u64 = 60 * 1024;
/// Requests waiting for their turn.
const MAX_WAITING: usize = 8;
/// A session nobody asks for this long ends.
const MAX_IDLE: Duration = Duration::from_secs(15 * 60);
/// How often the session looks for a request, and `ask` for its answer.
const LOOK: Duration = Duration::from_millis(20);
/// Characters of a call's arguments kept in the record.
const MAX_ARGS: usize = 1000;

/// Run one instance for the requests that arrive in `folder`.
pub fn serve(options: &Options, folder: &Path) -> Result<(), String> {
    let lock = claim(folder)?;
    let mut sorite = Instance::start(options)?;
    let result = if folder.starts_with(sorite.work()) {
        Err("the session folder is inside the workspace".into())
    } else {
        Session {
            folder,
            sorite: &mut sorite,
            options,
            calls: 0,
        }
        .run()
    };
    sorite.stop();
    let why = match &result {
        Ok(why) | Err(why) => why.clone(),
    };
    // Whoever still waits sees the reason once the lock is free.
    let _ = write_whole(&folder.join(ENDED), &format!("{why}\n"));
    let _ = std::fs::remove_file(folder.join(STATE));
    drop(lock);
    result.map(|why| eprintln!("sorite-dev-mcp: session ended: {why}"))
}

/// Create a folder that only this user can read.
#[cfg(unix)]
fn create_private(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(folder)
}

/// Create the folder with the access rules of the folder above it: name one
/// inside the user profile, such as the temporary folder.
#[cfg(not(unix))]
fn create_private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir(folder)
}

#[cfg(unix)]
fn is_private(folder: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    folder.mode() & 0o077 == 0
}

#[cfg(not(unix))]
fn is_private(_: &std::fs::Metadata) -> bool {
    true
}

/// Create the folder, or take over one whose session ended, and lock it.
fn claim(folder: &Path) -> Result<std::fs::File, String> {
    let shown = folder.display();
    if !folder.is_absolute() {
        return Err(format!("{shown}: the session folder is an absolute path"));
    }
    match create_private(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // Only a folder nobody else can enter: another user who made it
            // first could ask in it, and read the answers.
            let ours = std::fs::symlink_metadata(folder)
                .is_ok_and(|m| m.is_dir() && is_private(&m))
                && std::fs::symlink_metadata(folder.join(LOCK)).is_ok_and(|m| m.is_file());
            if !ours {
                return Err(format!(
                    "{shown} exists and is not a session folder; name a new one"
                ));
            }
        }
        Err(e) => return Err(format!("{shown}: {e}")),
    }
    let lock = std::fs::File::create(folder.join(LOCK)).map_err(|e| format!("{shown}: {e}"))?;
    lock.try_lock()
        .map_err(|_| format!("a session is running in {shown}"))?;
    for (path, _) in requests(folder) {
        let _ = std::fs::remove_file(path);
    }
    for name in [STATE, CALLS, ENDED] {
        let _ = std::fs::remove_file(folder.join(name));
    }
    Ok(lock)
}

/// Whether a session holds the folder's lock.
fn is_live(folder: &Path) -> bool {
    std::fs::File::open(folder.join(LOCK))
        .is_ok_and(|f| matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

/// Write a file so that a reader sees all of it or none.
fn write_whole(path: &Path, text: &str) -> Result<(), String> {
    let part = path.with_extension(format!("part{}", std::process::id()));
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Requests that wait, oldest first, with their ids.
fn requests(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".request")?;
            Some((e.path(), id.to_owned()))
        })
        .collect();
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

struct Session<'a> {
    folder: &'a Path,
    sorite: &'a mut Instance,
    options: &'a Options,
    calls: u32,
}

impl Session<'_> {
    /// Answer requests until something ends the session; why it ended.
    fn run(&mut self) -> Result<String, String> {
        let tools = self.sorite.tools(READY)?;
        self.publish(&tools)?;
        eprintln!(
            "sorite-dev-mcp: session ready in {} after {:.1} s, Sorite {} on {}",
            self.folder.display(),
            self.sorite.age().as_secs_f64(),
            self.sorite.pid(),
            self.sorite.work().display()
        );
        let mut asked = Instant::now();
        loop {
            // Between calls Sorite may change its tools or end the run.
            let mut changed = false;
            loop {
                match self.sorite.events.try_recv() {
                    Ok(Event::Ide(message)) => changed |= self.sorite.absorb(&message),
                    Ok(Event::IdeClosed) => return Ok(self.sorite_left()),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            if changed {
                let tools = self.sorite.current_tools().unwrap_or_default().to_vec();
                self.publish(&tools)?;
            }
            if self.sorite.age() > MAX_SESSION {
                return Ok("the session reached its 30-minute limit".into());
            }
            if asked.elapsed() > MAX_IDLE {
                return Ok("nothing was asked for 15 minutes".into());
            }
            let waiting = requests(self.folder);
            let Some((path, id)) = waiting.first() else {
                std::thread::sleep(LOOK);
                continue;
            };
            let request = read_request(path);
            let _ = std::fs::remove_file(path);
            let answer = match &request {
                Ok(request) if request["close"] == true => {
                    self.answer(id, &json!({"ok": "closing"}))?;
                    return Ok("closed on request".into());
                }
                Ok(request) => match self.call(request) {
                    Ok(answer) => answer,
                    Err(why) => {
                        let why = self.sorite.ended_why.clone().unwrap_or(why);
                        self.answer(id, &json!({"error": format!("the session ended: {why}")}))?;
                        return Err(why);
                    }
                },
                Err(why) => json!({"error": why}),
            };
            self.answer(id, &answer)?;
            asked = Instant::now();
        }
    }

    fn sorite_left(&self) -> String {
        self.sorite
            .ended_why
            .clone()
            .unwrap_or_else(|| "Sorite exited".into())
    }

    fn answer(&self, id: &str, answer: &Value) -> Result<(), String> {
        write_whole(
            &self.folder.join(format!("{id}.answer")),
            &answer.to_string(),
        )
    }

    fn publish(&self, tools: &[Value]) -> Result<(), String> {
        let state = json!({
            "workspace": self.sorite.work(),
            "sorite": self.sorite.pid(),
            "calls": self.options.calls,
            "minutes": self.options.minutes,
            "share": self.options.share,
            "trust": self.options.trust,
            "tools": tools,
        });
        write_whole(&self.folder.join(STATE), &state.to_string())
    }

    /// One call through the bridge. An error here ends the session; a
    /// refusal is an answer.
    fn call(&mut self, request: &Value) -> Result<Value, String> {
        let asked = request["tool"].as_str().unwrap_or_default();
        let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
        let Some(tool) = resolve(self.sorite.current_tools().unwrap_or_default(), asked) else {
            return Ok(json!({"error": format!("unknown tool `{asked}`")}));
        };
        let started = Instant::now();
        let outcome = self.sorite.call_blocking(&tool, args.clone(), CALL)?;
        let ms = (started.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
        self.calls += 1;
        let (ok, text) = match outcome {
            Ok(text) => (true, text),
            Err(why) => (false, why),
        };
        let mut kept: String = args.to_string().chars().take(MAX_ARGS).collect();
        kept.shrink_to_fit();
        let record = json!({
            "call": self.calls,
            "at_s": self.sorite.age().as_secs(),
            "tool": tool,
            "args": kept,
            "ok": ok,
            "ms": ms,
            "bytes": text.len(),
        });
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.folder.join(CALLS))
            .and_then(|mut f| writeln!(f, "{record}"))
            .map_err(|e| format!("{CALLS}: {e}"))?;
        Ok(json!({(if ok { "ok" } else { "error" }): text, "ms": ms, "call": self.calls}))
    }
}

/// The full name of `asked`: a listed name, or its middle part
/// (`read_range` for `sorite__read_range__v1`) where only one tool has it.
fn resolve(tools: &[Value], asked: &str) -> Option<String> {
    let names = || tools.iter().filter_map(|t| t["name"].as_str());
    if let Some(name) = names().find(|n| *n == asked) {
        return Some(name.to_owned());
    }
    let mut short = names().filter(|n| {
        n.strip_prefix("sorite__")
            .and_then(|n| n.rsplit_once("__v"))
            .is_some_and(|(n, _)| n == asked)
    });
    short
        .next()
        .filter(|_| short.next().is_none())
        .map(str::to_owned)
}

fn read_request(path: &Path) -> Result<Value, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_REQUEST {
        return Err(format!(
            "a request is a file of at most {MAX_REQUEST} bytes"
        ));
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .ok_or_else(|| "a request is one JSON object".into())
}

/// `cli ask <folder> …`: what a separate command line may do.
pub fn ask(folder: &Path, args: &[&str]) -> Result<(), String> {
    match args {
        ["list"] => {
            for tool in state(folder)?["tools"].as_array().into_iter().flatten() {
                let about = tool["description"].as_str().unwrap_or_default();
                let about = about.split_once(". ").map_or(about, |(first, _)| first);
                println!("{}: {about}", tool["name"].as_str().unwrap_or("?"));
            }
            Ok(())
        }
        ["describe", tool] => {
            let state = state(folder)?;
            let tools = state["tools"].as_array().cloned().unwrap_or_default();
            let name = resolve(&tools, tool).ok_or_else(|| format!("unknown tool `{tool}`"))?;
            let found = tools.iter().find(|t| t["name"] == name.as_str());
            println!("{:#}", found.unwrap_or(&Value::Null));
            Ok(())
        }
        ["status"] => {
            let mut state = state(folder)?;
            let calls = std::fs::read_to_string(folder.join(CALLS)).unwrap_or_default();
            state["tools"] = json!(state["tools"].as_array().map_or(0, Vec::len));
            state["calls_made"] = json!(calls.lines().count());
            println!("{state:#}");
            Ok(())
        }
        ["call", tool] => call(folder, tool, "{}"),
        ["call", tool, json] => call(folder, tool, json),
        ["close"] => request(folder, &json!({"close": true})).map(|_| ()),
        _ => Err(
            "cli ask <FOLDER> takes `list`, `describe <TOOL>`, `call <TOOL> [JSON]`, `status` or `close`"
                .into(),
        ),
    }
}

fn call(folder: &Path, tool: &str, args: &str) -> Result<(), String> {
    let args: Value = serde_json::from_str(args).map_err(|e| format!("arguments: {e}"))?;
    let answer = request(folder, &json!({"tool": tool, "args": args}))?;
    if let Some(ms) = answer["ms"].as_f64() {
        eprintln!("call {}: {ms} ms", answer["call"]);
    }
    match answer["ok"].as_str() {
        Some(text) => {
            println!("{text}");
            Ok(())
        }
        None => Err(format!(
            "refused: {}",
            answer["error"].as_str().unwrap_or("no reason given")
        )),
    }
}

fn ended(folder: &Path) -> String {
    match std::fs::read_to_string(folder.join(ENDED)) {
        Ok(why) => format!("the session ended: {}", why.trim()),
        Err(_) => format!("no session is running in {}", folder.display()),
    }
}

/// The session's state; waits while it is still starting.
fn state(folder: &Path) -> Result<Value, String> {
    let deadline = Instant::now() + READY;
    loop {
        if !is_live(folder) {
            return Err(ended(folder));
        }
        if let Ok(text) = std::fs::read_to_string(folder.join(STATE)) {
            return serde_json::from_str(&text).map_err(|e| format!("{STATE}: {e}"));
        }
        if Instant::now() > deadline {
            return Err("the session did not become ready in time".into());
        }
        std::thread::sleep(LOOK);
    }
}

/// Put one request into the folder and wait for its answer.
fn request(folder: &Path, request: &Value) -> Result<Value, String> {
    state(folder)?;
    let text = request.to_string();
    if text.len() as u64 > MAX_REQUEST {
        return Err(format!("a request is at most {MAX_REQUEST} bytes"));
    }
    if requests(folder).len() >= MAX_WAITING {
        return Err(format!("{MAX_WAITING} requests are waiting already"));
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let id = format!("{stamp:024}-{}", std::process::id());
    let (asked, answered) = (
        folder.join(format!("{id}.request")),
        folder.join(format!("{id}.answer")),
    );
    write_whole(&asked, &text)?;
    // Others may be served first, each within the time of one call.
    let deadline = Instant::now() + CALL * 2;
    let mut looked = Instant::now();
    loop {
        // The session is asked for before the answer is looked for: one
        // that ended wrote its last answer before.
        let gone = looked.elapsed() > Duration::from_millis(500) && {
            looked = Instant::now();
            !is_live(folder)
        };
        if let Ok(text) = std::fs::read_to_string(&answered) {
            let _ = std::fs::remove_file(&answered);
            return serde_json::from_str(&text).map_err(|e| format!("the answer: {e}"));
        }
        if gone || Instant::now() > deadline {
            let _ = std::fs::remove_file(&asked);
            return Err(if gone {
                ended(folder)
            } else {
                "no answer in time".into()
            });
        }
        std::thread::sleep(LOOK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("dev-mcp-session-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_serves_one_session_and_a_strangers_folder_is_left_alone() {
        let f = Folder::new("claim");
        assert!(
            claim(Path::new("relative"))
                .unwrap_err()
                .contains("absolute")
        );
        let lock = claim(&f.0).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&f.0).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "for this user only");
        }
        assert!(is_live(&f.0));
        assert!(claim(&f.0).unwrap_err().contains("a session is running"));
        std::fs::write(f.0.join("1.request"), "{}").unwrap();
        // The lock goes with its process, however that ends.
        drop(lock);
        assert!(!is_live(&f.0));
        assert!(ask(&f.0, &["list"]).unwrap_err().contains("no session"));
        std::fs::write(f.0.join(ENDED), "closed on request\n").unwrap();
        assert!(
            ask(&f.0, &["close"])
                .unwrap_err()
                .contains("closed on request")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let open_to = |mode| {
                std::fs::set_permissions(&f.0, std::fs::Permissions::from_mode(mode)).unwrap();
            };
            // Another user may have made it: they could ask in it.
            open_to(0o777);
            assert!(claim(&f.0).unwrap_err().contains("not a session folder"));
            open_to(0o700);
        }
        let _again = claim(&f.0).unwrap();
        assert!(requests(&f.0).is_empty(), "nothing is left from before");

        let other = Folder::new("stranger");
        std::fs::create_dir_all(&other.0).unwrap();
        std::fs::write(other.0.join("state.json"), "mine").unwrap();
        assert!(claim(&other.0).unwrap_err().contains("not a session"));
        assert_eq!(
            std::fs::read_to_string(other.0.join("state.json")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn short_names_need_one_match() {
        let tools = [
            json!({"name": "sorite__read_range__v1"}),
            json!({"name": "sorite__symbols__v1"}),
            json!({"name": "sorite__symbols__v2"}),
        ];
        let found = |n| resolve(&tools, n);
        assert_eq!(found("read_range").unwrap(), "sorite__read_range__v1");
        assert_eq!(found("sorite__symbols__v2").unwrap(), "sorite__symbols__v2");
        assert_eq!(found("symbols"), None, "which one is not guessed");
        assert_eq!(found("run_task"), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn requests_are_whole_bounded_files() {
        let f = Folder::new("requests");
        let _lock = claim(&f.0).unwrap();
        let path = f.0.join("1.request");
        for (text, fine) in [
            (r#"{"tool":"x"}"#.to_owned(), true),
            ("[1]".to_owned(), false),
            ("not json".to_owned(), false),
            (format!("{{\"a\":\"{}\"}}", "x".repeat(70_000)), false),
        ] {
            write_whole(&path, &text).unwrap();
            assert_eq!(read_request(&path).is_ok(), fine);
        }
        #[cfg(unix)]
        {
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink("/etc/hostname", &path).unwrap();
            assert!(read_request(&path).is_err(), "links are not followed");
        }
    }
}
