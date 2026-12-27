//! Registries: which one an image's name leads to, and signing in there
//! for one call.
//!
//! The person signs in in Sorite, for one connection. Only `docker login`
//! gets the secret, through its input, and what it writes is in a folder
//! that goes with the call. Or they let Docker use its own sign-in, which
//! Sorite neither reads nor keeps.

use ide_contracts::services::{ConnectionContext, ExecRequest};
use ide_contracts::{ContractError, ProgramCall};

use crate::inspect::said;

/// Where a name without a registry leads.
const HUB: &str = "docker.io";
/// Longest name of an image.
const MAX_NAME: usize = 256;

/// The name of an image a person or a file gives, as it can become an
/// argument. The engine checks the rest.
pub fn image_name(text: &str) -> Result<&str, ContractError> {
    let text = text.trim();
    let sound = text.len() <= MAX_NAME
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/:@".contains(c));
    if sound {
        Ok(text)
    } else {
        Err(ContractError::Unavailable {
            reason: format!("`{text}` is not a name of an image"),
        })
    }
}

/// The registry an image comes from and goes to.
pub fn of_image(name: &str) -> String {
    match name.split_once('/') {
        Some((first, _)) if first.contains(['.', ':']) || first == "localhost" => plain(first),
        _ => HUB.into(),
    }
}

/// One spelling of each registry, whatever a person wrote.
fn plain(place: &str) -> String {
    let place = place.trim().to_lowercase();
    let place = place.split_once("://").map_or(&*place, |(_, rest)| rest);
    let host = place.split('/').next().unwrap_or_default();
    match host {
        "index.docker.io" | "registry-1.docker.io" | "registry.docker.io" | "hub.docker.com" => {
            HUB.into()
        }
        host => host.into(),
    }
}

/// How the person is signed in to a registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// As the person wrote it: its secret has this name.
    place: String,
    host: String,
    user: String,
}

/// The sign-in of this connection for `host`.
pub fn sign_in(to: &ConnectionContext, host: &str) -> Option<SignIn> {
    to.sign_ins
        .iter()
        .find(|(place, _)| plain(place) == host)
        .map(|(place, user)| SignIn {
            place: place.clone(),
            host: host.to_owned(),
            user: user.clone(),
        })
}

impl SignIn {
    pub fn told(&self) -> String {
        format!("You are signed in to {} as {}", self.host, self.user)
    }

    /// Sign in for the rest of this call.
    pub fn enter(&self, to: &ConnectionContext) -> Result<(), ContractError> {
        let end = to.program.run(ExecRequest {
            sign_in: Some(self.place.clone()),
            ..ExecRequest::new(ProgramCall::new(
                "login",
                [
                    format!("--username={}", self.user),
                    "--password-stdin".into(),
                    "--".into(),
                    self.host.clone(),
                ],
            ))
        })?;
        if end.code == Some(0) {
            return Ok(());
        }
        // It warns first that what it writes is not encrypted.
        let mut errors = end.errors;
        errors.retain(|l| {
            let l = l.to_lowercase();
            !l.contains("warning") && !l.contains("credential") && !l.trim().is_empty()
        });
        Err(said(
            &format!("{} did not let {} in", self.host, self.user),
            &errors,
        ))
    }
}

/// How a call signs in, for the person and for its plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// With what they keep in Sorite.
    As(SignIn),
    /// Docker's own configuration.
    Own,
    None,
}

impl Entry {
    pub fn of(to: &ConnectionContext, host: &str, own: bool) -> Self {
        if own {
            return Self::Own;
        }
        sign_in(to, host).map_or(Self::None, Self::As)
    }

    pub fn told(&self, host: &str) -> String {
        match self {
            Self::As(s) => s.told(),
            Self::Own => "Docker uses its own settings and sign-in. They can name a program that \
                          keeps your passwords, which it then runs"
                .into(),
            Self::None => format!("You are not signed in to {host}"),
        }
    }

    pub fn enter(&self, to: &ConnectionContext) -> Result<(), ContractError> {
        match self {
            Self::As(s) => s.enter(to),
            Self::Own | Self::None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_one_registry() {
        for (name, host) in [
            ("alpine", "docker.io"),
            ("ana/api:2", "docker.io"),
            ("docker.io/library/alpine:3", "docker.io"),
            ("index.docker.io/ana/api", "docker.io"),
            ("ghcr.io/ana/api@sha256:ab", "ghcr.io"),
            ("localhost/api", "localhost"),
            ("127.0.0.1:5055/ana/api:1", "127.0.0.1:5055"),
        ] {
            assert_eq!(of_image(name), host, "{name}");
        }
        for (written, host) in [
            ("https://index.docker.io/v1/", "docker.io"),
            ("https://GHCR.io", "ghcr.io"),
            ("localhost:5000/", "localhost:5000"),
        ] {
            assert_eq!(plain(written), host);
        }
    }

    #[test]
    fn what_is_no_name_never_becomes_an_argument() {
        for wrong in ["", "-x", "--help", "a b", "a\nb", "$(x)", "/a", "a;b"] {
            assert!(image_name(wrong).is_err(), "{wrong}");
        }
        assert_eq!(image_name(" ghcr.io/a/b:1 ").unwrap(), "ghcr.io/a/b:1");
    }
}
