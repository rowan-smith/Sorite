//! The AI workbench (AW-013): keeping, opening and finding conversations,
//! an answer arriving in pieces, agent runs side by side, and turning AI
//! off and on again.
//!
//! `cargo run --release -p sorite-perf -- --conversations [--iterations N]
//! [--json]`. The model is a program of this process on the loopback
//! address; nothing leaves the machine. Core side only: every figure named
//! `owner` is time the session's thread was busy. Advisory numbers.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::ai::registry::Purpose;
use ide_core::ai_session::AgentStart;
use ide_core::ai_workbench::ActivationCause;
use ide_core::conversation_store::{ConversationId, MAX_CONVERSATIONS, TurnKind};
use serde_json::{Value, json};

use super::{measure, memory_json, new_ide, summarize};

type Report = (Vec<Value>, Vec<Value>, Vec<String>);

/// The answer the model streams, in pieces of [`PIECE`] bytes.
const ANSWER: usize = 200 * 1024;
const PIECE: usize = 64;

pub fn run(n: usize) -> Result<Report, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let io = |e: std::io::Error| e.to_string();
    let config = dir.path().join("config");
    let root = dir.path().join("work");
    fs::create_dir_all(&config).map_err(io)?;
    fs::create_dir_all(root.join("src")).map_err(io)?;
    fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").map_err(io)?;
    let url = serve().map_err(io)?;
    fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
        ),
    )
    .map_err(io)?;

    let (mut results, mut memory, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    let mut ide = new_ide(&config, None);
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    ide.set_workspace_trust(true).map_err(|e| e.to_string())?;
    ide.set_workspace_sharing(true).map_err(|e| e.to_string())?;
    spin(&mut ide, Duration::from_secs(1), &mut Vec::new());
    memory.push(memory_json("AI on, not used"));
    notes.push(format!("not used: {}", residue()));
    activate(&mut ide)?;
    memory.push(memory_json("AI workbench active, no conversation"));

    // Keeping what is said.
    let line = "What does this function do, and who calls it? ".repeat(20);
    let (short, _) = filled(&mut ide, 300, &line)?;
    let (long, mut early) = filled(&mut ide, 10_000, &line)?;
    results.push(summarize("append_1k_owner", &mut early));
    let big = filled(&mut ide, 1, &line)?.0;
    let four = "x".repeat(4 * 1024);
    let mut full = Vec::new();
    for _ in 0..126 {
        let started = Instant::now();
        ide.conversation_append(&big, TurnKind::Answer, &four)?;
        full.push(started.elapsed());
    }
    let mut last = full.split_off(full.len() - 20);
    results.push(summarize("append_4k_to_a_full_file_owner", &mut last));
    let answer = "word ".repeat(ANSWER / 5);
    let mut long_answers = Vec::new();
    for _ in 0..n.clamp(3, 20) {
        let id = filled(&mut ide, 1, &line)?.0;
        let started = Instant::now();
        ide.conversation_append(&id, TurnKind::Answer, &answer)?;
        long_answers.push(started.elapsed());
    }
    results.push(summarize("append_200k_answer_owner", &mut long_answers));
    memory.push(memory_json("after 10,300 messages kept"));

    // Opening and finding them. Turning AI off drops what was read.
    for (name, id, turns) in [("300", &short, 300u32), ("10000", &long, 10_000)] {
        let mut opened = Vec::new();
        for _ in 0..n {
            restart(&mut ide)?;
            let started = Instant::now();
            ide.conversation_turns(id, turns - 50, 50)?;
            opened.push(started.elapsed());
        }
        results.push(summarize(
            &format!("open_{name}_messages_owner"),
            &mut opened,
        ));
    }
    let (mut asked, mut turns, mut ended) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..n.min(20) {
        // Another word each time: the same one is not searched again.
        let word = format!("no such words {i}");
        let began = Instant::now();
        loop {
            let started = Instant::now();
            let result = ide.conversation_search(&word, true, true)?;
            asked.push(started.elapsed());
            if !result.searching {
                break;
            }
            spin(&mut ide, Duration::from_millis(1), &mut turns);
        }
        ended.push(began.elapsed());
    }
    results.push(summarize("find_in_text_owner", &mut asked));
    results.push(summarize("find_in_text_complete", &mut ended));

    // Nearly as many as the store keeps: the chats below add theirs.
    let kept = ide.conversation_list(false, true).len();
    for _ in kept..MAX_CONVERSATIONS - 20 {
        ide.conversation_start(&line)?;
    }
    let mut opened = Vec::new();
    for _ in 0..n.min(10) {
        ide.set_ai_enabled(false);
        ide.set_ai_enabled(true);
        let started = Instant::now();
        activate(&mut ide)?;
        opened.push(started.elapsed());
    }
    results.push(summarize(
        "activate_with_1980_conversations_owner",
        &mut opened,
    ));
    let mut list = measure(n, || {
        std::hint::black_box(ide.conversation_list(false, true));
    });
    results.push(summarize("list_1980_conversations_owner", &mut list));
    memory.push(memory_json("1,980 conversations"));

    // An answer in small pieces.
    let mut turns = Vec::new();
    let mut whole = Vec::new();
    for _ in 0..n.clamp(3, 10) {
        let preview = ide.with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "Explain it"))?;
        let started = Instant::now();
        ide.chat_send(preview)?;
        until(&mut ide, &mut turns, |ide| ide.ai().idle())?;
        whole.push(started.elapsed());
        ide.chat_bind(None)?;
    }
    results.push(summarize("answer_200k_owner_turn", &mut turns));
    results.push(summarize("answer_200k_complete", &mut whole));
    memory.push(memory_json("after long answers"));

    // Two runs at once, stopped while they work.
    let mut turns = Vec::new();
    let mut stops = Vec::new();
    for round in 0..n.clamp(3, 10) {
        for i in 0..2 {
            let start = AgentStart {
                accept_unknown_cost: true,
                writes: false,
                ..AgentStart::new(&format!("Look at the code, {round} {i}"))
            };
            ide.with_ai(|ai, ide| ai.agent_start_run(ide, start))
                .map_err(|e| format!("{e:?}"))?;
        }
        spin(&mut ide, Duration::from_millis(200), &mut turns);
        let runs: Vec<_> = ide.ai().agent_runs().map(|(id, _)| id).collect();
        let started = Instant::now();
        ide.with_ai(|ai, ide| {
            for id in runs {
                ai.agent_end(ide, id, "measured");
            }
        });
        stops.push(started.elapsed());
        spin(&mut ide, Duration::from_millis(50), &mut Vec::new());
    }
    results.push(summarize("two_runs_owner_turn", &mut turns));
    results.push(summarize("stop_two_runs_owner", &mut stops));

    // Off and on.
    let before = residue();
    let mut off = Vec::new();
    for _ in 0..10 {
        let started = Instant::now();
        ide.set_ai_enabled(false);
        off.push(started.elapsed());
        spin(&mut ide, Duration::from_millis(100), &mut Vec::new());
        ide.set_ai_enabled(true);
        activate(&mut ide)?;
        ide.conversation_turns(&long, 0, 50)?;
    }
    results.push(summarize("turn_off_owner", &mut off));
    ide.set_ai_enabled(false);
    spin(&mut ide, Duration::from_secs(2), &mut Vec::new());
    memory.push(memory_json("AI off after ten times off and on"));
    notes.push(format!("in use: {before}; off again: {}", residue()));
    let mut idle = measure(n * 10, || {
        ide.poll(Instant::now());
    });
    results.push(summarize("idle_turn_ai_off_owner", &mut idle));

    // One conversation filled until it takes no more.
    ide.set_ai_enabled(true);
    activate(&mut ide)?;
    let id = (ide.conversation_list(false, true).first())
        .map(|c| c.id.clone())
        .ok_or("no conversation")?;
    let mut filling = Vec::new();
    let refused = loop {
        let started = Instant::now();
        let kept = ide.conversation_append(&id, TurnKind::Answer, &answer);
        filling.push(started.elapsed());
        if let Err(why) = kept {
            break why;
        }
    };
    let messages = filling.len() - 1;
    results.push(summarize("fill_a_conversation_owner", &mut filling));
    let mut opened = Vec::new();
    for _ in 0..n.min(10) {
        restart(&mut ide)?;
        let started = Instant::now();
        ide.conversation_turns(&id, 0, 5)?;
        opened.push(started.elapsed());
    }
    results.push(summarize("open_a_full_conversation_owner", &mut opened));
    memory.push(memory_json("a conversation at its limit"));
    notes.push(format!(
        "full after {messages} answers of {} KiB: {refused}",
        ANSWER / 1024
    ));
    ide.shutdown();
    results.push(json!({"name": "conversations_bound", "conversations": MAX_CONVERSATIONS}));
    Ok((results, memory, notes))
}

fn activate(ide: &mut Ide) -> Result<(), String> {
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .map(|_| ())
}

fn restart(ide: &mut Ide) -> Result<(), String> {
    ide.set_ai_enabled(false);
    ide.set_ai_enabled(true);
    activate(ide)
}

/// A conversation of `turns` messages, and how long each was kept for.
fn filled(
    ide: &mut Ide,
    turns: usize,
    text: &str,
) -> Result<(ConversationId, Vec<Duration>), String> {
    let id = ide.conversation_start(text)?;
    let mut took = Vec::new();
    for i in 1..turns {
        let kind = match i % 2 {
            0 => TurnKind::Prompt,
            _ => TurnKind::Answer,
        };
        let started = Instant::now();
        ide.conversation_append(&id, kind, text)?;
        took.push(started.elapsed());
    }
    Ok((id, took))
}

fn until(
    ide: &mut Ide,
    turns: &mut Vec<Duration>,
    done: impl Fn(&Ide) -> bool,
) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        if Instant::now() > end {
            return Err("it did not end".into());
        }
        spin(ide, Duration::from_millis(1), turns);
    }
    Ok(())
}

/// Poll for `time`, keeping how long each turn took.
fn spin(ide: &mut Ide, time: Duration, turns: &mut Vec<Duration>) {
    let end = Instant::now() + time;
    loop {
        let started = Instant::now();
        ide.poll(started);
        turns.push(started.elapsed());
        if Instant::now() >= end {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Threads and open files of this process (Linux).
fn residue() -> String {
    let count = |path: &str| fs::read_dir(path).map_or(0, Iterator::count);
    format!(
        "{} threads, {} open files",
        count("/proc/self/task"),
        count("/proc/self/fd")
    )
}

/// A model on the loopback address: a long answer for a chat, a one-step
/// plan for a run.
fn serve() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/v1", listener.local_addr()?);
    std::thread::Builder::new()
        .name("model".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || answer(stream));
            }
        })?;
    Ok(url)
}

fn answer(mut stream: std::net::TcpStream) {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let body = loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
            let length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if data.len() >= end + 4 + length {
                break String::from_utf8_lossy(&data[end + 4..]).into_owned();
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    };
    let mut out = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
    let mut piece = |text: &str| {
        out.push_str(&format!(
            "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n"
        ));
    };
    if body.contains("Explain it") {
        let word = "word ".repeat(PIECE / 5);
        for _ in 0..ANSWER / word.len() {
            piece(&word);
        }
    } else {
        piece("1. Look at the code");
    }
    out.push_str(
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
    );
    for part in out.as_bytes().chunks(16 * 1024) {
        if stream.write_all(part).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
