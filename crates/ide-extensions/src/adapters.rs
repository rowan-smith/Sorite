//! Declared protocol adapters (manifest format 4, PF-014): a language
//! server or debug adapter the user installed, started by Sorite over the
//! protocols it already implements.
//!
//! The manifest is data only. It names the program by its **tool name**,
//! which Sorite resolves through the toolchain service and the user's
//! overrides; a path, a program in the package or in the workspace is
//! never run. Arguments are a list passed to the program as they are: no
//! shell, no command string, and only the variables listed here are
//! replaced. Initialisation options and launch arguments are data.
//!
//! Starting one needs the root's permission to run programs, the
//! extension's `process.languageServer` or `process.debugAdapter`
//! permission for that workspace, and the user's approval of the resolved
//! program, recorded with its identity (see `install::AdapterApproval`).

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::manifest::Manifest;
use crate::permissions::Permission;

/// Adapters per manifest.
pub const MAX_ADAPTERS: usize = 8;
/// Languages one adapter serves.
pub const MAX_ADAPTER_LANGUAGES: usize = 8;
/// Arguments per adapter, and bytes per argument.
pub const MAX_ARGS: usize = 32;
pub const MAX_ARG: usize = 512;
/// Serialised size of initialisation options or launch arguments.
pub const MAX_OPTIONS_BYTES: usize = 16 * 1024;
/// Variables an argument may contain: the language server's root folder
/// and a folder private to the server under the user's configuration.
pub const ARG_VARIABLES: &[&str] = &["{root}", "{data}"];
/// Variables a launch argument string may contain: the program being
/// debugged and its folder.
pub const LAUNCH_VARIABLES: &[&str] = &["{program}", "{cwd}"];

/// What the program speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AdapterKind {
    /// The Language Server Protocol over standard input and output.
    LanguageServer,
    /// The Debug Adapter Protocol over standard input and output.
    DebugAdapter,
}

impl AdapterKind {
    /// The permission an adapter of this kind needs.
    pub fn permission(self) -> Permission {
        match self {
            Self::LanguageServer => Permission::ProcessLanguageServer,
            Self::DebugAdapter => Permission::ProcessDebugAdapter,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LanguageServer => "language server",
            Self::DebugAdapter => "debug adapter",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::LanguageServer => "language-server",
            Self::DebugAdapter => "debug-adapter",
        }
    }
}

/// `[[contributes.adapters]]` (format 4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterContribution {
    /// Local id; the provider id is `<extension>/<id>`.
    pub id: String,
    pub kind: AdapterKind,
    /// Languages this extension contributes that the adapter serves.
    pub languages: Vec<String>,
    /// The program's tool name (`gopls`), never a path.
    pub tool: String,
    /// Arguments, passed as they are; [`ARG_VARIABLES`] are replaced.
    #[serde(default)]
    pub args: Vec<String>,
    /// Language servers: `initializationOptions`, as data.
    #[serde(default)]
    pub initialization_options: Option<serde_json::Value>,
    /// Debug adapters: the `adapterID` sent in `initialize`.
    #[serde(default)]
    pub adapter_type: Option<String>,
    /// Debug adapters: the `launch` arguments; strings may use
    /// [`LAUNCH_VARIABLES`].
    #[serde(default)]
    pub launch: Option<serde_json::Value>,
}

impl AdapterContribution {
    /// What the user approves besides the program itself: a change to any
    /// of these asks again. SHA-256 over a fixed encoding.
    pub fn launch_digest(&self) -> String {
        let canonical = serde_json::json!({
            "kind": self.kind.name(),
            "languages": self.languages,
            "tool": self.tool,
            "args": self.args,
            "initialization_options": self.initialization_options,
            "adapter_type": self.adapter_type,
            "launch": self.launch,
        });
        let digest = Sha256::digest(canonical.to_string().as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Replace whole occurrences of `{name}` variables in every string of
/// `value` (keys are left alone).
pub fn substitute(value: &serde_json::Value, variables: &[(&str, &str)]) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::String(text) => Value::String(substitute_text(text, variables)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| substitute(v, variables)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, variables)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Replace the listed `{name}` variables in one string.
pub fn substitute_text(text: &str, variables: &[(&str, &str)]) -> String {
    let mut out = text.to_owned();
    for (name, value) in variables {
        out = out.replace(name, value);
    }
    out
}

/// `{...}` names in `text` that are not in `allowed`.
fn unknown_variables<'a>(text: &'a str, allowed: &[&str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start..=start + len];
        let looks_like_variable = name.len() > 2
            && name[1..name.len() - 1]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_');
        if looks_like_variable && !allowed.contains(&name) {
            found.push(name);
        }
        rest = &rest[start + len + 1..];
    }
    found
}

fn strings(value: &serde_json::Value, out: &mut Vec<String>) {
    use serde_json::Value;
    match value {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// A tool name as the toolchain service knows it.
pub(crate) fn valid_tool(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
        && !s.contains("..")
}

fn valid_adapter_type(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Problems with the adapters of a format 4 manifest, as (key path,
/// adapter id, message).
pub(crate) fn problems(manifest: &Manifest) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if manifest.manifest_version < 4 {
        // The format gate already reports them.
        return out;
    }
    let adapters = &manifest.contributes.adapters;
    if adapters.len() > MAX_ADAPTERS {
        out.push((
            "contributes.adapters".into(),
            String::new(),
            format!("at most {MAX_ADAPTERS} adapters"),
        ));
    }
    let mut served = std::collections::BTreeSet::new();
    for (i, adapter) in adapters.iter().enumerate().take(MAX_ADAPTERS) {
        let path = format!("contributes.adapters.{i}");
        let mut problem = |field: &str, message: String| {
            let at = if field.is_empty() {
                path.clone()
            } else {
                format!("{path}.{field}")
            };
            out.push((at, adapter.id.clone(), message));
        };
        // The program.
        if adapter.tool.contains(['/', '\\']) || adapter.tool.starts_with('.') {
            problem(
                "tool",
                format!(
                    "`{}` is a path; name the tool instead (Sorite finds the program with its toolchain service and never runs one from the extension or the workspace)",
                    adapter.tool
                ),
            );
        } else if !valid_tool(&adapter.tool) {
            problem(
                "tool",
                format!("`{}` is not a valid tool name", adapter.tool),
            );
        }
        // Languages: this extension's own, one adapter of a kind each.
        if adapter.languages.is_empty() || adapter.languages.len() > MAX_ADAPTER_LANGUAGES {
            problem(
                "languages",
                format!("name 1 to {MAX_ADAPTER_LANGUAGES} languages"),
            );
        }
        for language in &adapter.languages {
            if !manifest
                .contributes
                .languages
                .iter()
                .any(|l| l.id == *language)
            {
                problem(
                    "languages",
                    format!(
                        "`{language}` is not a language this extension contributes (built-in languages keep their own providers)"
                    ),
                );
            }
            if !served.insert((adapter.kind, language.clone())) {
                problem(
                    "languages",
                    format!("`{language}` has two {}s", adapter.kind.label()),
                );
            }
        }
        // Arguments: a bounded list, no interpretation.
        if adapter.args.len() > MAX_ARGS {
            problem("args", format!("at most {MAX_ARGS} arguments"));
        }
        for (j, arg) in adapter.args.iter().enumerate() {
            if arg.len() > MAX_ARG || arg.contains('\0') {
                problem(
                    &format!("args.{j}"),
                    format!("arguments are at most {MAX_ARG} bytes, without NUL"),
                );
            }
            for name in unknown_variables(arg, ARG_VARIABLES) {
                problem(
                    &format!("args.{j}"),
                    format!(
                        "unknown variable `{name}`; arguments may use {}",
                        ARG_VARIABLES.join(", ")
                    ),
                );
            }
        }
        // Data, bounded.
        for (field, value) in [
            ("initialization_options", &adapter.initialization_options),
            ("launch", &adapter.launch),
        ] {
            let Some(value) = value else { continue };
            if !value.is_object() {
                problem(field, "must be a table".into());
            }
            if value.to_string().len() > MAX_OPTIONS_BYTES {
                problem(field, format!("larger than {MAX_OPTIONS_BYTES} bytes"));
            }
        }
        match adapter.kind {
            AdapterKind::LanguageServer => {
                if adapter.adapter_type.is_some() || adapter.launch.is_some() {
                    problem(
                        "",
                        "`adapter_type` and `launch` are for debug adapters".into(),
                    );
                }
            }
            AdapterKind::DebugAdapter => {
                if adapter.initialization_options.is_some() {
                    problem("initialization_options", "is for language servers".into());
                }
                match &adapter.adapter_type {
                    None => problem("adapter_type", "debug adapters need one".into()),
                    Some(t) if !valid_adapter_type(t) => {
                        problem("adapter_type", format!("`{t}` is not a valid adapter type"))
                    }
                    Some(_) => {}
                }
                if let Some(launch) = &adapter.launch {
                    let mut texts = Vec::new();
                    strings(launch, &mut texts);
                    for text in &texts {
                        for name in unknown_variables(text, LAUNCH_VARIABLES) {
                            problem(
                                "launch",
                                format!(
                                    "unknown variable `{name}`; launch arguments may use {}",
                                    LAUNCH_VARIABLES.join(", ")
                                ),
                            );
                        }
                    }
                }
            }
        }
        // The permission that lets the user approve it.
        let needed = adapter.kind.permission();
        if !manifest.permissions.iter().any(|p| p.permission == needed) {
            problem(
                "",
                format!("a {} needs the `{needed}` permission", adapter.kind.label()),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_found_and_replaced_literally() {
        assert_eq!(
            unknown_variables("--x={root}/{home}", ARG_VARIABLES),
            ["{home}"]
        );
        assert!(unknown_variables("$(rm -rf /); {root} | `x`", ARG_VARIABLES).is_empty());
        assert!(unknown_variables("{ not a variable }", ARG_VARIABLES).is_empty());
        assert_eq!(
            substitute_text("{root}/a {root}", &[("{root}", "/w")]),
            "/w/a /w"
        );
        let value = serde_json::json!({"program": "{program}", "list": ["{cwd}", 3]});
        assert_eq!(
            substitute(&value, &[("{program}", "/w/p"), ("{cwd}", "/w")]),
            serde_json::json!({"program": "/w/p", "list": ["/w", 3]})
        );
    }

    #[test]
    fn tool_names_are_never_paths() {
        for ok in [
            "gopls",
            "lua-language-server",
            "clangd-18",
            "ide-fake-lsp",
            "x.y+z",
        ] {
            assert!(valid_tool(ok), "{ok}");
        }
        for bad in [
            "", "../x", "/bin/sh", "a/b", "a\\b", ".hidden", "a b", "a;b", "$(x)",
        ] {
            assert!(!valid_tool(bad), "{bad}");
        }
    }
}
