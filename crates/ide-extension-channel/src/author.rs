//! What an extension is written with. An extension is an ordinary program
//! whose `main` calls [`serve`]:
//!
//! ```no_run
//! use ide_extension_channel::author::{Extension, Sorite, serve};
//! use ide_extension_channel::Answer;
//! use serde_json::Value;
//!
//! struct Todo;
//!
//! impl Extension for Todo {
//!     fn call(&mut self, name: &str, input: &Value, sorite: &mut Sorite) -> Result<Answer, String> {
//!         let path = input["path"].as_str().ok_or("no path")?;
//!         let text = sorite.read(path, None, None)?;
//!         Ok(Answer::Text { text: format!("{name}: {}", text.matches("TODO").count()) })
//!     }
//! }
//!
//! fn main() {
//!     serve(Todo);
//! }
//! ```

use std::io::{BufReader, Stdin};

use serde_json::Value;

use crate::{Answer, Ask, FromExtension, INTERFACE, MAX_MESSAGE, ToExtension, receive, send};

/// An extension.
pub trait Extension {
    /// Do what `name` says. An error is told to the person; it ends the
    /// call and nothing else.
    fn call(&mut self, name: &str, input: &Value, sorite: &mut Sorite) -> Result<Answer, String>;
}

/// Sorite, as an extension sees it during a call. Each request can be
/// refused, for example because the person took a permission back.
#[derive(Debug)]
pub struct Sorite {
    input: BufReader<Stdin>,
    next: u64,
}

impl Sorite {
    fn tell(&self, message: &FromExtension) {
        if send(&mut std::io::stdout().lock(), message).is_err() {
            // Sorite is gone.
            std::process::exit(0);
        }
    }

    fn hear(&mut self) -> ToExtension {
        match receive(&mut self.input, MAX_MESSAGE) {
            Ok(Some(body)) => match serde_json::from_slice(&body) {
                Ok(message) => message,
                Err(_) => std::process::exit(1),
            },
            Ok(None) => std::process::exit(0),
            Err(_) => std::process::exit(1),
        }
    }

    /// Ask for something and wait for the answer.
    pub fn ask(&mut self, ask: Ask) -> Result<String, String> {
        self.next += 1;
        let id = self.next;
        self.tell(&FromExtension::Ask { id, ask });
        loop {
            if let ToExtension::Told { id: of, result } = self.hear()
                && of == id
            {
                return result;
            }
        }
    }

    /// Lines of a file, from 1, the last included; all of it without them.
    pub fn read(
        &mut self,
        path: &str,
        start_line: Option<u32>,
        end_line: Option<u32>,
    ) -> Result<String, String> {
        self.ask(Ask::Read {
            path: path.to_owned(),
            start_line,
            end_line,
        })
    }

    /// A line for the record of this extension, which the person can read.
    pub fn log(&mut self, line: &str) {
        self.tell(&FromExtension::Log {
            line: line.to_owned(),
        });
    }
}

/// Answer calls until Sorite is gone.
pub fn serve(mut extension: impl Extension) {
    let mut sorite = Sorite {
        input: BufReader::new(std::io::stdin()),
        next: 0,
    };
    loop {
        match sorite.hear() {
            ToExtension::Hello { .. } => sorite.tell(&FromExtension::Hello { version: INTERFACE }),
            ToExtension::Call {
                id, name, input, ..
            } => {
                let result = extension.call(&name, &input, &mut sorite);
                let answer = FromExtension::Answer {
                    id,
                    result: result.map(Answer::bounded),
                };
                // Too long is an error of this call, not the end.
                let long = serde_json::to_vec(&answer).map_or(true, |b| b.len() > MAX_MESSAGE);
                sorite.tell(&if long {
                    FromExtension::Answer {
                        id,
                        result: Err("the answer is longer than 1 MiB".into()),
                    }
                } else {
                    answer
                });
            }
            ToExtension::Told { .. } => {}
        }
    }
}
