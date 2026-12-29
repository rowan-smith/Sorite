use ide_extension_channel::Answer;
use ide_extension_channel::author::{Extension, Sorite, serve};
use serde_json::Value;

struct Conversion;

impl Extension for Conversion {
    fn call(&mut self, _: &str, input: &Value, _: &mut Sorite) -> Result<Answer, String> {
        let text = sorite_sample_extensions::markdown(input["text"].as_str().unwrap_or_default());
        Ok(Answer::Text { text })
    }
}

fn main() {
    serve(Conversion);
}
