//! What `docker version` says, and whether Sorite can work with it.

use ide_contracts::{ContractError, services::ExecEnd};
use serde::Deserialize;

/// The oldest Engine API that Sorite works with: Docker 25 (January 2024).
/// Docker's own current engines accept nothing older either.
pub const OLDEST_API: (u32, u32) = (1, 44);
const OLDEST: &str = "Sorite needs Docker 25 (API 1.44) or later";

/// The answer to `docker version --format json`. Everything in it comes
/// from outside, so nothing has to be there.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Versions {
    pub client: Side,
    pub server: Option<Side>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Side {
    pub platform: Platform,
    pub version: String,
    pub api_version: String,
    /// The newest the program itself speaks; `ApiVersion` is what it
    /// agreed on with the engine.
    #[serde(rename = "DefaultAPIVersion")]
    pub default_api_version: String,
    pub os: String,
    pub arch: String,
    pub kernel_version: String,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Platform {
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Component {
    pub name: String,
    pub version: String,
}

fn api(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::Unavailable {
        reason: reason.into(),
    }
}

/// Read the answer; an engine or a program that is too old is an error.
pub fn read(end: &ExecEnd) -> Result<(Versions, Side), ContractError> {
    let versions = serde_json::from_slice::<Versions>(&end.output).ok();
    if let Some(v) = &versions
        && let Some(server) = &v.server
    {
        if !server.components.iter().any(|c| c.name == "Engine") {
            return Err(unavailable(
                "what answers there is not a Docker engine; other engines are not supported",
            ));
        }
        if api(&server.api_version).is_none_or(|a| a < OLDEST_API) {
            return Err(unavailable(format!(
                "the engine is Docker {}. {OLDEST}",
                server.version
            )));
        }
        if api(&v.client.default_api_version).is_some_and(|a| a < OLDEST_API) {
            return Err(unavailable(format!(
                "the installed Docker program is version {}. {OLDEST}",
                v.client.version
            )));
        }
        return Ok((v.clone(), server.clone()));
    }
    let said = end.errors.join(" ");
    let said = said.trim();
    if said.contains("permission denied") {
        return Err(unavailable(
            "you may not use this engine. Its socket is for administrators and the group `docker`, whose members can do what an administrator can",
        ));
    }
    if said.contains("API version") || said.contains("client version") {
        return Err(unavailable(format!(
            "the engine and the installed Docker program do not fit together. {OLDEST} for both. Docker said: {said}"
        )));
    }
    if versions.is_none() {
        return Err(unavailable(format!(
            "the installed Docker program gave no answer Sorite can read. {OLDEST}"
        )));
    }
    Err(unavailable(if said.is_empty() {
        "the engine does not answer".to_owned()
    } else {
        format!("the engine does not answer. Docker said: {said}")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(code: i32, output: &str, errors: &str) -> ExecEnd {
        ExecEnd {
            code: Some(code),
            output: output.into(),
            errors: vec![errors.to_owned()],
        }
    }

    fn answer(client: &str, server: &str, component: &str) -> String {
        format!(
            r#"{{"Client":{{"Version":"c","ApiVersion":"{server}","DefaultAPIVersion":"{client}"}},"Server":{{"Version":"s","ApiVersion":"{server}","Components":[{{"Name":"{component}","Version":"s"}}],"New":[1]}}}}"#
        )
    }

    #[test]
    fn versions_that_fit_are_read() {
        let real = include_str!("../tests/fixtures/version-29.9.3.json");
        let (all, server) = read(&end(0, real, "")).unwrap();
        assert_eq!(all.client.version, "29.9.3");
        assert_eq!(
            (server.version.as_str(), server.os.as_str()),
            ("29.9.3", "linux")
        );
        assert_eq!(server.components.len(), 4);
        assert!(read(&end(0, &answer("1.44", "1.44", "Engine"), "")).is_ok());
    }

    #[test]
    fn what_does_not_fit_says_why() {
        let why = |code, out: &str, err: &str| read(&end(code, out, err)).unwrap_err().to_string();
        let engine = |c, s| answer(c, s, "Engine");
        assert!(why(0, &engine("1.56", "1.43"), "").contains("the engine is Docker s"));
        assert!(why(0, &engine("1.56", "9"), "").contains("the engine is Docker s"));
        assert!(why(0, &engine("1.43", "1.44"), "").contains("program is version c"));
        assert!(why(0, &answer("1.56", "1.56", "Podman Engine"), "").contains("not a Docker"));
        let none = r#"{"Client":{"Version":"29"},"Server":null}"#;
        assert!(why(1, none, "failed to connect to the docker API").contains("does not answer"));
        assert!(why(1, none, "").ends_with("the engine does not answer"));
        assert!(why(1, none, "permission denied while trying").contains("group `docker`"));
        assert!(why(1, none, "client version 1.30 is too old").contains("fit together"));
        // Before 23, `--format json` printed the word itself.
        assert!(why(0, "json\n", "").contains("no answer Sorite can read"));
        assert!(why(0, &"[".repeat(100_000), "").contains("no answer Sorite can read"));
    }
}
