//! Java debugging (019): the Microsoft Java debugger (`java-debug`, EPL-1.0)
//! runs inside Eclipse JDT LS as a plugin bundle. The host keeps the
//! project's JDT LS running, asks it for the main class's class path
//! (`vscode.java.resolveClasspath`) and to start the debug adapter
//! (`vscode.java.startDebugSession`, answering a loopback port), then
//! speaks the Debug Adapter Protocol to that port (contract 3.2,
//! [`AdapterTransport::LanguageServer`]).
//!
//! The plugin is installed by the user, like JDT LS: a
//! `com.microsoft.java.debug.plugin-<version>.jar` in `$JAVA_DEBUG_HOME`
//! or the usual folders below. Sorite does not download it. Attaching to a
//! running JVM (by JDWP port) is not offered yet.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{
    AdapterTransport, DebugConfig, DebugRequest, Invocation, LanguageProvider, LaunchPlan,
    ProviderError, ProviderId, ProviderRole, ServerCommand, ServerHandshake, ServerResolve,
};
use serde_json::json;

use crate::providers::id;

const PLUGIN_PREFIX: &str = "com.microsoft.java.debug.plugin-";

/// Folders searched for the plugin, most specific first.
fn plugin_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut folders: Vec<PathBuf> = std::env::var_os("JAVA_DEBUG_HOME")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(home) = &home {
        folders.push(home.join(".local/share/java-debug"));
    }
    if cfg!(target_os = "linux") {
        folders.push("/opt/java-debug".into());
        folders.push("/usr/share/java/java-debug".into());
    }
    if cfg!(target_os = "macos")
        && let Some(home) = &home
    {
        folders.push(home.join("Library/Application Support/java-debug"));
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        folders.push(PathBuf::from(local).join("java-debug"));
    }
    folders
}

/// The newest java-debug plugin bundle in `folders`.
pub fn find_plugin_in(folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().find_map(|folder| {
        let mut jars: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let version = name.strip_prefix(PLUGIN_PREFIX)?.strip_suffix(".jar")?;
                let parts: Vec<u64> = version.split('.').map_while(|p| p.parse().ok()).collect();
                (!parts.is_empty() && entry.path().is_file()).then(|| (parts, entry.path()))
            })
            .collect();
        jars.sort();
        jars.pop().map(|(_, path)| path)
    })
}

/// The installed java-debug plugin bundle, if any.
pub fn find_plugin() -> Option<PathBuf> {
    find_plugin_in(&plugin_folders())
}

/// The fully qualified main class of a source file: its `package`
/// declaration and file name.
pub fn main_class(source: &Path) -> Result<String, ProviderError> {
    let invalid = |m: String| Err(ProviderError::Invalid(m));
    if source.extension().is_none_or(|e| e != "java") {
        return invalid(format!("{} is not a Java source file", source.display()));
    }
    let Some(text) = crate::read_small(source) else {
        return invalid(format!("{} could not be read", source.display()));
    };
    if !text.contains("main(") {
        return invalid(format!("{} has no main method", source.display()));
    }
    let class = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut in_comment = false;
    for line in text.lines() {
        let mut line = line.trim();
        if in_comment {
            match line.find("*/") {
                Some(end) => {
                    in_comment = false;
                    line = line[end + 2..].trim();
                }
                None => continue,
            }
        }
        if line.starts_with("/*") {
            if !line.contains("*/") {
                in_comment = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with("//") || line.starts_with('@') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("package ") {
            let package = rest.split(';').next().unwrap_or_default().trim();
            if package.is_empty()
                || !package
                    .split('.')
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
            {
                return invalid(format!("{} has an unreadable package", source.display()));
            }
            return Ok(format!("{package}.{class}"));
        }
        break;
    }
    Ok(class)
}

/// java-debug takes the program's arguments as one string it splits like
/// a shell: quote those with spaces; refuse quotes it would misread.
pub fn program_arguments(args: &[String]) -> Result<String, ProviderError> {
    args.iter()
        .map(|a| {
            if a.contains('"') {
                Err(ProviderError::Invalid(
                    "a Java program argument cannot contain a double quote".into(),
                ))
            } else if a.is_empty() || a.chars().any(char::is_whitespace) {
                Ok(format!("\"{a}\""))
            } else {
                Ok(a.clone())
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join(" "))
}

/// The folder holding the build file above `source`, else its folder.
fn project_folder(source: &Path) -> PathBuf {
    source
        .ancestors()
        .skip(1)
        .find(|d| {
            [
                "pom.xml",
                "build.gradle",
                "build.gradle.kts",
                "settings.gradle",
            ]
            .iter()
            .any(|f| d.join(f).is_file())
        })
        .or_else(|| source.parent())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

#[derive(Debug)]
pub struct JavaDebug {
    id: ProviderId,
}

impl JavaDebug {
    pub fn new() -> Self {
        Self {
            id: id("sorite.java/debug"),
        }
    }
}

impl Default for JavaDebug {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for JavaDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }
    fn debugs_single_files(&self) -> bool {
        true
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        if matches!(config.request, DebugRequest::Module { .. }) {
            return Err(DebugRequest::module_refused("Java"));
        }
        if matches!(config.request, DebugRequest::Connect { .. }) {
            return Err(DebugRequest::connect_refused("Java"));
        }
        if matches!(config.request, DebugRequest::Page { .. }) {
            return Err(DebugRequest::page_refused("Java"));
        }
        let DebugRequest::Launch { program, args } = &config.request else {
            return Err(ProviderError::Failed(
                "Attaching to a running JVM is not supported yet; start it from Sorite instead."
                    .into(),
            ));
        };
        if find_plugin().is_none() {
            return Err(ProviderError::Failed(format!(
                "Java debugging needs the java-debug plugin for JDT LS ({PLUGIN_PREFIX}<version>.jar) in $JAVA_DEBUG_HOME or ~/.local/share/java-debug; Sorite does not download it."
            )));
        }
        let main_class = main_class(program)?;
        let folder = project_folder(program);
        let cwd = config.cwd.clone().unwrap_or_else(|| folder.clone());
        let mut arguments = json!({
            "type": "java",
            "name": config.name,
            "request": "launch",
            "mainClass": main_class,
            "args": program_arguments(args)?,
            "cwd": cwd,
            "console": "internalConsole",
            "stopOnEntry": false,
        });
        if !config.env.is_empty() {
            arguments["env"] = json!(config.env);
        }
        // Run and Debug use the same JDK: the project's.
        if let Some(java) = config.toolchain.as_deref().and_then(project_java) {
            arguments["javaExec"] = json!(java);
        }
        Ok(LaunchPlan {
            // Started by JDT LS, not by the host.
            adapter: Invocation {
                program: PathBuf::from("jdtls"),
                args: Vec::new(),
                cwd: folder,
                env: BTreeMap::new(),
            },
            adapter_id: "java".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            // Showing a value can call `toString()`.
            locals_without_side_effects: false,
            transport: AdapterTransport::LanguageServer {
                language: "java".into(),
                resolve: vec![ServerResolve {
                    command: ServerCommand {
                        command: "vscode.java.resolveClasspath".into(),
                        arguments: vec![json!(main_class), serde_json::Value::Null],
                    },
                    copy: vec![
                        ("/0".into(), "/modulePaths".into()),
                        ("/1".into(), "/classPaths".into()),
                    ],
                }],
                start: ServerCommand {
                    command: "vscode.java.startDebugSession".into(),
                    arguments: Vec::new(),
                },
                // Releases after 0.53.1 answer `{host, port, authToken}`
                // and accept only a client that sends the token first.
                handshake: Some(ServerHandshake {
                    token: "/authToken".into(),
                    prefix: "JavaDebug-Auth: ".into(),
                    suffix: "\r\n\r\n".into(),
                }),
            },
        })
    }
}

/// The `java` of the JDK `toolchain` names: its `java` program (what a
/// project's choice is saved as), whose links are followed to the JDK.
pub(crate) fn project_java(toolchain: &Path) -> Option<PathBuf> {
    let java = crate::providers::jdk_home(toolchain)?
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    java.is_file().then_some(java)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_class_comes_from_the_package_and_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Main.java");
        std::fs::write(
            &file,
            "/* licence\n * text */\n// note\n@Gen\npackage com.acme.app;\n\npublic class Main { public static void main(String[] a) {} }\n",
        )
        .unwrap();
        assert_eq!(main_class(&file).unwrap(), "com.acme.app.Main");
        std::fs::write(
            &file,
            "public class Main { static void main(String[] a) {} }\n",
        )
        .unwrap();
        assert_eq!(main_class(&file).unwrap(), "Main");
        std::fs::write(&file, "package x;\nclass Main {}\n").unwrap();
        assert!(
            main_class(&file)
                .unwrap_err()
                .to_string()
                .contains("no main")
        );
        let other = dir.path().join("main.kt");
        std::fs::write(&other, "fun main() {}").unwrap();
        assert!(main_class(&other).is_err());
    }

    #[test]
    fn arguments_are_quoted_for_the_debugger_and_quotes_are_refused() {
        let args =
            |a: &[&str]| program_arguments(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&["a", "b c", ""]).unwrap(), "a \"b c\" \"\"");
        assert!(args(&["say \"hi\""]).is_err());
    }

    #[test]
    fn the_newest_plugin_is_found() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "com.microsoft.java.debug.plugin-0.9.0.jar",
            "com.microsoft.java.debug.plugin-0.53.1.jar",
            "com.microsoft.java.debug.plugin-0.53.0.jar",
            "other.jar",
        ] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let found = find_plugin_in(&[dir.path().join("missing"), dir.path().to_path_buf()]);
        assert_eq!(
            found.unwrap().file_name().unwrap(),
            "com.microsoft.java.debug.plugin-0.53.1.jar"
        );
        assert_eq!(find_plugin_in(&[dir.path().join("missing")]), None);
    }
}
