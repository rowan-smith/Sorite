//! Sorite's own code inside a language server (ADR 0108 stage 2).
//!
//! Microsoft's Roslyn language server loads an assembly by path and passes
//! it messages, through requests that Visual Studio uses (`_vs_…`) and
//! public but experimental interfaces. The manager loads the extension the
//! first time something asks for it, checks which handlers it has and
//! which exact versions are running, and only then uses it. A request
//! that arrives meanwhile waits. When a check fails the extension is
//! dropped with the reason, and the server serves everything else.

use serde_json::Value;

use super::ServerExtension;

pub const ACTIVATE: &str = "server/_vs_activateExtension";
pub const DEACTIVATE: &str = "server/_vs_deactivateExtension";
pub const DISPATCH_WORKSPACE: &str = "workspace/_vs_dispatchExtensionMessage";
pub const DISPATCH_DOCUMENT: &str = "textDocument/_vs_dispatchExtensionMessage";

/// Marked under `experimental` for servers whose extension is installed.
pub const QUERY_FACTS_KEY: &str = "sorite.queryFacts";

/// How an error starts after which the extension is gone from the server.
pub(crate) const UNLOADED: &str = "the extension was unloaded";

/// A step of loading the extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Activate,
    Hello,
}

/// How far the extension is loaded in one server process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum State {
    /// Nothing asked for it yet: it is not in the process.
    #[default]
    Unused,
    Loading,
    Ready,
    /// Not used again by this process, and why.
    Failed(String),
}

/// The exception the server reports for an extension, in one line.
fn exception(value: &Value) -> Option<String> {
    let e = value.get("extensionException").filter(|e| !e.is_null())?;
    let text = |key: &str| e.get(key).and_then(Value::as_str).unwrap_or("");
    let line = format!("{}: {}", text("ClassName"), text("Message"));
    Some(
        line.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(300)
            .collect(),
    )
}

/// Whether both handlers were found in the loaded extension.
pub(crate) fn loaded(config: &ServerExtension, value: &Value) -> Result<(), String> {
    if let Some(why) = exception(value) {
        return Err(why);
    }
    for (list, wanted) in [
        ("workspaceMessageHandlers", &config.hello),
        ("documentMessageHandlers", &config.queries),
    ] {
        let found = value
            .get(list)
            .and_then(Value::as_array)
            .is_some_and(|l| l.iter().any(|h| h.as_str() == Some(wanted)));
        if !found {
            return Err(format!("the server found no handler {wanted} in it"));
        }
    }
    Ok(())
}

/// Whether the versions are exactly those the provider names.
pub(crate) fn versions(config: &ServerExtension, value: &Value) -> Result<(), String> {
    let hello: Value =
        serde_json::from_str(&answer(value)?).map_err(|e| format!("malformed versions: {e}"))?;
    let text = |key: &str| hello.get(key).and_then(Value::as_str).unwrap_or("unknown");
    if hello.get("contract").and_then(Value::as_u64) != Some(u64::from(config.contract)) {
        return Err(format!("it does not speak contract {}", config.contract));
    }
    if text("extension") != config.version {
        return Err(format!(
            "its version is {}, and this Sorite needs {}",
            text("extension"),
            config.version
        ));
    }
    if !config.servers.iter().any(|s| s == text("compiler")) {
        return Err(format!(
            "it was tested with server version {}, and this one is {}",
            config.servers.join(", "),
            text("compiler")
        ));
    }
    Ok(())
}

/// The text a handler answered.
pub(crate) fn answer(value: &Value) -> Result<String, String> {
    let why = exception(value);
    if value.get("extensionWasUnloaded") == Some(&Value::Bool(true)) {
        return Err(format!(
            "{UNLOADED}: {}",
            why.as_deref().unwrap_or("the server gave no reason")
        ));
    }
    if let Some(why) = why {
        return Err(format!("the extension failed: {why}"));
    }
    value
        .get("response")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "the extension gave no answer".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config() -> ServerExtension {
        ServerExtension {
            id: "x".into(),
            version: "1.0.0".into(),
            servers: vec!["5.13.0".into()],
            contract: 1,
            hello: "Hello".into(),
            queries: "Queries".into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_the_named_versions_and_handlers_are_used() {
        let c = config();
        let ok =
            json!({"workspaceMessageHandlers": ["Hello"], "documentMessageHandlers": ["Queries"]});
        assert_eq!(loaded(&c, &ok), Ok(()));
        let none = json!({"workspaceMessageHandlers": ["Hello"], "documentMessageHandlers": []});
        assert!(loaded(&c, &none).unwrap_err().contains("Queries"));
        let hello = |contract: u32, extension: &str, compiler: &str| {
            let text = json!({"contract": contract, "extension": extension, "compiler": compiler});
            json!({ "response": text.to_string() })
        };
        assert_eq!(versions(&c, &hello(1, "1.0.0", "5.13.0")), Ok(()));
        for (answer, says) in [
            (hello(2, "1.0.0", "5.13.0"), "contract"),
            (hello(1, "1.0.1", "5.13.0"), "1.0.1"),
            (hello(1, "1.0.0", "5.14.0"), "5.14.0"),
            (json!({"response": "{}"}), "contract"),
            (json!({"response": "nope"}), "malformed"),
            (json!({}), "no answer"),
        ] {
            let err = versions(&c, &answer).unwrap_err();
            assert!(err.contains(says), "{err}");
        }
    }

    #[test]
    fn an_exception_is_an_error_and_an_unload_says_so() {
        let e = json!({"ClassName": "E", "Message": "line\nbreak"});
        let err = answer(&json!({"response": "", "extensionException": e})).unwrap_err();
        assert_eq!(err, "the extension failed: E: line break");
        let err = answer(&json!({"response": "", "extensionWasUnloaded": true})).unwrap_err();
        assert!(err.starts_with(UNLOADED), "{err}");
    }
}
