//! Stands in for the program that runs extensions and for an extension at
//! once, for tests of what Sorite does with one. Plays no part in what is
//! said about containment: this is an ordinary program.

use std::time::Duration;

use ide_extension_channel::author::{Extension, Sorite, serve};
use ide_extension_channel::{Answer, Ask, HOST_INTERFACE, Loaded, MAX_MODULE, receive, send};
use serde_json::Value;

struct Fake;

impl Extension for Fake {
    fn call(&mut self, name: &str, input: &Value, sorite: &mut Sorite) -> Result<Answer, String> {
        let text = |text: String| Ok(Answer::Text { text });
        match name {
            // Whatever the input says, as an extension could.
            "ask" => {
                let ask: Ask = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
                text(sorite.ask(ask)?)
            }
            "echo" => text(input.to_string()),
            "note" => {
                sorite.log("a line");
                Ok(Answer::Nothing)
            }
            "wait" => {
                std::thread::sleep(Duration::from_secs(60));
                Ok(Answer::Nothing)
            }
            other => Err(format!("no such call: {other}")),
        }
    }
}

fn main() {
    let mut module = Vec::new();
    {
        let mut input = std::io::stdin().lock();
        for _ in 0..2 {
            let Ok(Some(body)) = receive(&mut input, MAX_MODULE) else {
                return;
            };
            module = body;
        }
    }
    let yes = Loaded::Yes {
        version: HOST_INTERFACE,
        // For the test that Sorite does not go on then.
        confined: module != b"not held",
    };
    if send(&mut std::io::stdout().lock(), &yes).is_ok() {
        serve(Fake);
    }
}
