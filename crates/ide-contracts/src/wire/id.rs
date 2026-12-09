//! Validated identifiers. One grammar for the whole workspace; parsing is a
//! single bounded pass and never panics on untrusted text.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::ContractError;

/// Longest extension or contract id, in bytes.
pub const MAX_ID_LEN: usize = 64;
/// Longest qualified id (`extension/local`), in bytes.
pub const MAX_QUALIFIED_LEN: usize = 128;

/// A local name: lowercase ASCII letters and digits in parts joined by `-`
/// or `_` (`go-to`, `task_runner`), 1 to 64 bytes, no empty part.
fn valid_segment(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_ID_LEN {
        return false;
    }
    let mut previous_separator = true;
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' => previous_separator = false,
            b'-' | b'_' if !previous_separator => previous_separator = true,
            _ => return false,
        }
    }
    !previous_separator
}

/// `publisher.extension`: at least two dot-separated segments.
fn valid_extension(s: &str) -> bool {
    s.len() <= MAX_ID_LEN && s.contains('.') && s.split('.').all(valid_segment)
}

/// `sorite.<area>[.<name>...]`: each part starts with a lowercase letter
/// and holds ASCII letters and digits (camelCase allowed).
fn valid_contract(s: &str) -> bool {
    s.len() <= MAX_ID_LEN
        && s.starts_with("sorite.")
        && s.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident, $what:literal, $check:expr, $grammar:literal) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(Arc<str>);

        impl $name {
            /// Validate `text`.
            pub fn parse(text: &str) -> Result<Self, ContractError> {
                let check: fn(&str) -> bool = $check;
                if check(text) {
                    Ok(Self(Arc::from(text)))
                } else {
                    Err(ContractError::invalid($what, concat!("must be ", $grammar)))
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({:?})", stringify!($name), &*self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = ContractError;
            fn try_from(text: String) -> Result<Self, ContractError> {
                Self::parse(&text)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0.to_string()
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

id_type!(
    /// `publisher.extension`, lowercase (`sorite.rust`, `acme.todo-marks`).
    ExtensionId,
    "extension id",
    valid_extension,
    "`publisher.extension` in lowercase letters, digits, `-` and `_`, at most 64 bytes"
);

id_type!(
    /// `publisher.extension/local-name`: providers, commands, views, tools.
    QualifiedId,
    "qualified id",
    |s| {
        s.len() <= MAX_QUALIFIED_LEN
            && s.split_once('/')
                .is_some_and(|(owner, local)| valid_extension(owner) && valid_segment(local))
    },
    "`publisher.extension/name` in lowercase letters, digits, `-` and `_`, at most 128 bytes"
);

id_type!(
    /// `sorite.<area>[.<name>...]` (`sorite.vcs.provider`).
    ContractId,
    "contract id",
    valid_contract,
    "`sorite.<area>.<name>` in ASCII letters and digits, each part starting lowercase, at most 64 bytes"
);

id_type!(
    /// A user-configured execution target (a WSL distribution, an SSH host,
    /// a container), named in lowercase.
    TargetId,
    "target id",
    valid_segment,
    "lowercase letters, digits, `-` and `_`, at most 64 bytes"
);

impl QualifiedId {
    /// The extension part (`publisher.extension`).
    pub fn extension(&self) -> &str {
        self.0.split_once('/').map_or("", |(owner, _)| owner)
    }

    /// The local part after `/`.
    pub fn local(&self) -> &str {
        self.0.split_once('/').map_or("", |(_, local)| local)
    }

    /// `extension/local`, validated.
    pub fn join(extension: &ExtensionId, local: &str) -> Result<Self, ContractError> {
        Self::parse(&format!("{extension}/{local}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar() {
        for good in ["sorite.rust", "acme.todo-marks", "a1.b_c.d"] {
            assert!(ExtensionId::parse(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "rust",
            "Acme.x",
            "acme..x",
            "acme.x-",
            "acme.-x",
            "acme.x--y",
            "a.b/c",
            "a. b",
        ] {
            assert!(ExtensionId::parse(bad).is_err(), "{bad}");
        }
        let q = QualifiedId::parse("sorite.vcs/git").unwrap();
        assert_eq!((q.extension(), q.local()), ("sorite.vcs", "git"));
        for bad in [
            "sorite.vcs",
            "sorite/git",
            "sorite.vcs/",
            "sorite.vcs/a/b",
            "sorite.vcs/Git",
        ] {
            assert!(QualifiedId::parse(bad).is_err(), "{bad}");
        }
        assert!(ContractId::parse("sorite.vcs.provider").is_ok());
        assert!(ContractId::parse("sorite.language.semanticTokens").is_ok());
        for bad in [
            "sorite",
            "other.x",
            "sorite.Bad",
            "sorite.a-b",
            "sorite..x",
            "sorite.x.",
        ] {
            assert!(ContractId::parse(bad).is_err(), "{bad}");
        }
        assert!(
            ExtensionId::parse(&format!("a.{}", "b".repeat(63))).is_err(),
            "length bound"
        );
    }
}
