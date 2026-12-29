//! Behaves well or badly on request. Built for `wasm32-wasip1`.

use std::collections::HashMap;
use std::io::Write;

use ide_extension_channel::author::{Extension, Sorite, serve};
use ide_extension_channel::{Answer, Ask, Item, MAX_MESSAGE, frame};
use serde_json::Value;

struct Test {
    calls: u64,
}

fn text(text: impl Into<String>) -> Result<Answer, String> {
    Ok(Answer::Text { text: text.into() })
}

fn raw(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

impl Extension for Test {
    fn call(&mut self, name: &str, input: &Value, sorite: &mut Sorite) -> Result<Answer, String> {
        self.calls += 1;
        let given = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
        match name {
            "echo" => text(given("text")),
            "calls" => text(self.calls.to_string()),
            "read" => text(sorite.read(&given("path"), None, None)?),
            "note" => {
                sorite.log(&given("text"));
                Ok(Answer::Nothing)
            }
            "words" => {
                // A hash table and the time, as an ordinary author uses them.
                let begun = std::time::Instant::now();
                let mut seen: HashMap<String, u32> = HashMap::new();
                for word in given("text").split_whitespace() {
                    *seen.entry(word.to_owned()).or_default() += 1;
                }
                let date = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?;
                if date.as_secs() < 1_700_000_000 || begun.elapsed().as_secs() > 60 {
                    return Err("the time is wrong".into());
                }
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort();
                text(format!("{seen:?}"))
            }
            "items" => Ok(Answer::Items {
                items: vec![
                    Item {
                        text: "x".into(),
                        path: None,
                        line: None,
                    };
                    12_000
                ],
                cut: false,
            }),

            "loop" => loop {
                std::hint::black_box(0);
            },
            // Answers, and works on when nobody asked.
            "work-on" => {
                raw(&frame(
                    format!(
                        r#"{{"type":"answer","id":{},"result":{{"Ok":{{"answer":"nothing"}}}}}}"#,
                        input["id"]
                    )
                    .as_bytes(),
                ));
                loop {
                    std::hint::black_box(0);
                }
            }
            "memory" => {
                let mut held: Vec<Vec<u8>> = Vec::new();
                loop {
                    held.push(vec![1; 1 << 20]);
                    std::hint::black_box(&held);
                }
            }
            "deep" => {
                fn down(n: u64) -> u64 {
                    std::hint::black_box(if n == u64::MAX { 0 } else { down(n + 1) + 1 })
                }
                text(down(0).to_string())
            }
            "panic" => panic!("it went wrong"),
            "exit" => std::process::exit(3),
            "large" => {
                raw(&frame(&vec![b'x'; MAX_MESSAGE + 1]));
                Ok(Answer::Nothing)
            }
            "long-answer" => text("x".repeat(MAX_MESSAGE)),
            "malformed" => {
                raw(b"Content-Length: nonsense\r\n\r\n");
                Ok(Answer::Nothing)
            }
            "endless" => {
                raw(b"Content-Length: 99999999999\r\n\r\n");
                Ok(Answer::Nothing)
            }
            "not-json" => {
                raw(&frame(b"{\"type\":\"answer\""));
                Ok(Answer::Nothing)
            }
            "unasked" => {
                raw(&frame(
                    br#"{"type":"answer","id":999,"result":{"Err":"x"}}"#,
                ));
                Ok(Answer::Nothing)
            }
            "flood" => {
                for _ in 0..100_000 {
                    let _ = sorite.ask(Ask::Projects);
                }
                Ok(Answer::Nothing)
            }
            "unknown" => {
                raw(&frame(b"{\"type\":\"\\u001b[2J\"}"));
                Ok(Answer::Nothing)
            }
            "fault-after" => {
                eprint!("{}", given("text"));
                std::process::abort();
            }
            "fail" => Err(given("text")),
            "flood-faults" => {
                if input["answer"] == true {
                    let done = r#"{"type":"answer","id":ID,"result":{"Ok":{"answer":"nothing"}}}"#;
                    raw(&frame(
                        done.replace("ID", &input["id"].to_string()).as_bytes(),
                    ));
                }
                loop {
                    let _ = std::io::stderr().write_all(b"\n");
                }
            }
            "flood-log" => {
                for _ in 0..100_000 {
                    sorite.log("x");
                }
                Ok(Answer::Nothing)
            }
            "say" => {
                for i in 0..150 {
                    eprintln!("{i} {}", "ä".repeat(3000));
                }
                eprintln!("\u{1b}[2J");
                Ok(Answer::Nothing)
            }
            // Does not read what comes next.
            "deaf" => {
                raw(&frame(
                    format!(
                        r#"{{"type":"answer","id":{},"result":{{"Ok":{{"answer":"nothing"}}}}}}"#,
                        input["id"]
                    )
                    .as_bytes(),
                ));
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }

            // Not through Sorite: what the system lets it do.
            "file" => std::fs::read_to_string(given("path"))
                .map(|t| Answer::Text { text: t })
                .map_err(|e| e.to_string()),
            "folder" => std::fs::read_dir(given("path"))
                .map(|_| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "write" => std::fs::write(given("path"), "x")
                .map(|()| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "network" => std::net::TcpStream::connect(given("address"))
                .map(|_| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "udp" => std::net::UdpSocket::bind("127.0.0.1:0")
                .map(|_| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "thread" => std::thread::Builder::new()
                .spawn(|| ())
                .map(|_| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "start" => std::process::Command::new(given("path"))
                .status()
                .map(|_| Answer::Nothing)
                .map_err(|e| e.to_string()),
            "surroundings" => text(format!(
                "{:?} {:?}",
                std::env::args().collect::<Vec<_>>(),
                std::env::vars().collect::<Vec<_>>()
            )),
            other => Err(format!("no such call: {other}")),
        }
    }
}

fn main() {
    serve(Test { calls: 0 });
}
