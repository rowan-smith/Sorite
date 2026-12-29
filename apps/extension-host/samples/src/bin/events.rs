use ide_extension_channel::Answer;
use ide_extension_channel::author::{Extension, Sorite, serve};
use serde_json::Value;

struct Events(sorite_sample_extensions::Notes);

impl Extension for Events {
    fn call(&mut self, _: &str, input: &Value, _: &mut Sorite) -> Result<Answer, String> {
        let given = |key: &str| input[key].as_str().unwrap_or_default();
        Ok(self.0.saved(given("path"), given("text")))
    }
}

fn main() {
    serve(Events(sorite_sample_extensions::Notes::default()));
}
