use ide_extension_channel::Answer;
use ide_extension_channel::author::{Extension, Sorite, serve};
use serde_json::Value;

struct Language;

impl Extension for Language {
    fn call(&mut self, _: &str, input: &Value, _: &mut Sorite) -> Result<Answer, String> {
        let text = sorite_sample_extensions::toml(input["text"].as_str().unwrap_or_default())?;
        Ok(Answer::Text { text })
    }
}

fn main() {
    serve(Language);
}
