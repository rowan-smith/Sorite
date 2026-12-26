//! The prototype extension as an ordinary program: framed JSON on standard
//! input and output (ADR 0013). The same source is built for the machine
//! (a process) and for `wasm32-wasip2` (a component), so that a comparison
//! shows the boundary and not two programs.

use std::io::{BufReader, Write};

use ert_contract::{Answer, Call, FromExtension, MAX_MESSAGE, ToExtension, encode, read};

struct Link {
    input: BufReader<std::io::Stdin>,
    next: u64,
}

impl Link {
    fn send(&self, message: &FromExtension) {
        self.raw(&encode(&serde_json::to_vec(message).expect("plain data")));
    }

    fn raw(&self, bytes: &[u8]) {
        let mut out = std::io::stdout().lock();
        if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
            std::process::exit(0);
        }
    }

    fn receive(&mut self) -> ToExtension {
        match read(&mut self.input) {
            Some(body) => serde_json::from_slice(&body).expect("the host speaks the protocol"),
            _ => std::process::exit(0),
        }
    }

    fn read_text(&mut self, path: &str) -> Result<String, String> {
        self.next += 1;
        let id = self.next;
        self.send(&FromExtension::ReadText {
            id,
            path: path.to_owned(),
        });
        loop {
            if let ToExtension::Host { id: of, result } = self.receive()
                && of == id
            {
                return result;
            }
        }
    }
}

fn main() {
    let mut link = Link {
        input: BufReader::new(std::io::stdin()),
        next: 0,
    };
    loop {
        let ToExtension::Request { id, call, .. } = link.receive() else {
            continue;
        };
        let deaf = matches!(&call, Call::Misbehave { how } if how == "deaf");
        let result = answer(&mut link, call);
        link.send(&FromExtension::Reply { id, result });
        if deaf {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    }
}

fn answer(link: &mut Link, call: Call) -> Result<Answer, String> {
    Ok(match call {
        Call::Contract => Answer::Contract {
            // A third argument makes it one for another contract (a test).
            major: std::env::args()
                .nth(3)
                .and_then(|m| m.parse().ok())
                .unwrap_or(ert_contract::CONTRACT.0),
            minor: ert_contract::CONTRACT.1,
        },
        Call::Symbols { path } => Answer::Symbols {
            symbols: ert_contract::symbols(&link.read_text(&path)?),
        },
        Call::Organise { text } => Answer::Text {
            text: ert_contract::organise(&text),
        },
        Call::Decorate { first_line, text } => Answer::Spans {
            spans: ert_contract::decorate(first_line, &text),
        },
        Call::Echo { data } => Answer::Text { text: data },
        Call::Misbehave { how } => Answer::Text {
            text: misbehave(link, &how)?,
        },
    })
}

fn misbehave(link: &mut Link, how: &str) -> Result<String, String> {
    match how {
        "loop" => loop {
            std::hint::black_box(0);
        },
        // No misbehaviour, only much to compute.
        "compute" => {
            let mut x = std::hint::black_box(1_u32);
            for _ in 0..50_000_000 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
            }
            Ok(x.to_string())
        }
        "memory" => {
            let mut held: Vec<Vec<u8>> = Vec::new();
            loop {
                held.push(vec![1; 1 << 20]);
                std::hint::black_box(&held);
                // Slower than a loop could be, so that the test never
                // endangers the machine it runs on.
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
        // Answers, then never reads again.
        "deaf" => Ok(String::new()),
        "crash" => std::process::abort(),
        "large" => Ok("x".repeat(MAX_MESSAGE + 1)),
        "malformed" => {
            link.raw(b"Content-Length: nonsense\r\n\r\n");
            Ok(String::new())
        }
        "endless" => {
            link.raw(b"Content-Length: 99999999999\r\n\r\n");
            Ok(String::new())
        }
        "not-json" => {
            link.raw(&encode(b"{\"type\":\"reply\""));
            Ok(String::new())
        }
        "flood" => {
            let mut refused = 0u32;
            for _ in 0..100_000 {
                refused += u32::from(link.read_text("allowed.txt").is_err());
            }
            Ok(format!("{refused} refused"))
        }
        // Not through the host: what the operating system lets it do.
        "file" => std::fs::read_to_string(std::env::args().nth(1).unwrap_or_default())
            .map_err(|e| e.to_string()),
        "network" => {
            let address = std::env::args().nth(2).unwrap_or_default();
            std::net::TcpStream::connect(address)
                .map(|_| "connected".into())
                .map_err(|e| e.to_string())
        }
        "udp" => std::net::UdpSocket::bind("127.0.0.1:0")
            .map(|_| "bound".into())
            .map_err(|e| e.to_string()),
        "write" => std::fs::write(
            std::env::args().nth(1).unwrap_or_default() + ".written",
            "x",
        )
        .map(|()| "written".into())
        .map_err(|e| e.to_string()),
        other => Err(format!("no such way: {other}")),
    }
}
