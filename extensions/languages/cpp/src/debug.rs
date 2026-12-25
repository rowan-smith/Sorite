//! Native debugging of built C and C++ programs: lldb-dap (LLVM) first,
//! else GDB 14 or newer through its built-in Debug Adapter Protocol
//! interpreter (`gdb -i=dap`). Both come from the shared `native-debug`
//! probes; neither is downloaded. The program is always an executable a
//! build reported (CMake File API, Meson introspection or a standalone
//! compile), never a guessed path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::providers::id;
use ide_language_api::prelude::{
    DebugConfig, DebugRequest, Invocation, LanguageProvider, LaunchPlan, ProviderError, ProviderId,
    ProviderRole,
};

/// The oldest GDB with `-i=dap`.
const GDB_DAP_MAJOR: u32 = 14;

#[derive(Debug)]
pub(crate) struct NativeDebug {
    id: ProviderId,
}

impl NativeDebug {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.cpp/native-debug"),
        }
    }
}

/// The major version at the start of a resolved tool's label
/// (`14.2, system`).
fn major(label: &str) -> Option<u32> {
    label
        .split(|c: char| !c.is_ascii_digit())
        .find(|p| !p.is_empty())?
        .parse()
        .ok()
}

enum Adapter {
    Lldb(PathBuf),
    Gdb(PathBuf),
}

impl LanguageProvider for NativeDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }

    fn debug_adapters(&self) -> &'static [&'static str] {
        &["lldb-dap", "gdb"]
    }

    fn thread_waits(&self) -> &[ide_language_api::concurrency::WaitRule] {
        ide_language_api::concurrency::NATIVE_WAITS
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let gdb = config
            .tools
            .all("gdb")
            .iter()
            .find(|t| major(&t.label).is_some_and(|m| m >= GDB_DAP_MAJOR));
        // A named adapter is used or refused, never replaced.
        let named = config.adapter.as_deref();
        let lldb = config
            .tools
            .get("lldb-dap")
            .filter(|_| named != Some("gdb"));
        let gdb = gdb.filter(|_| named != Some("lldb-dap"));
        let adapter_version = match (lldb, gdb) {
            (Some(_), _) => config.tools.version("lldb-dap").map(str::to_owned),
            (None, Some(t)) => t.version.clone(),
            (None, None) => None,
        };
        let adapter = match (lldb, gdb) {
            (Some(path), _) => Adapter::Lldb(path.to_path_buf()),
            (None, Some(t)) => Adapter::Gdb(t.path.clone()),
            (None, None) if named == Some("lldb-dap") => {
                return Err(ProviderError::Failed("lldb-dap was not found: install LLDB (LLVM 18 or newer), or clear the debug adapter to use another".into()));
            }
            (None, None) if named == Some("gdb") => {
                return Err(ProviderError::Failed(format!(
                    "GDB {GDB_DAP_MAJOR} or newer was not found: install it, or clear the debug adapter to use another"
                )));
            }
            (None, None) => {
                let old = config.tools.all("gdb").first().map(|t| t.label.clone());
                return Err(ProviderError::Failed(match old {
                    Some(label) => format!(
                        "No debug adapter: GDB {label} is older than {GDB_DAP_MAJOR} (no -i=dap) and lldb-dap was not found. Install LLDB (LLVM 18 or newer) or GDB {GDB_DAP_MAJOR}+; Sorite does not download debuggers."
                    ),
                    None => "No debug adapter: install LLDB (lldb-dap, LLVM 18 or newer) or GDB 14 or newer from your system packages, or set an override in the Development Environment view; Sorite does not download debuggers.".into(),
                }));
            }
        };
        let cwd = match &config.request {
            DebugRequest::Module { .. } => return Err(DebugRequest::module_refused("C and C++")),
            DebugRequest::Connect { .. } => return Err(DebugRequest::connect_refused("C and C++")),
            DebugRequest::Page { .. } => return Err(DebugRequest::page_refused("C and C++")),
            DebugRequest::Launch { program, .. } => {
                if !program.is_absolute() || !program.is_file() {
                    return Err(ProviderError::Invalid(format!(
                        "{} is not a built executable; build the target first",
                        program.display()
                    )));
                }
                config
                    .cwd
                    .clone()
                    .or_else(|| program.parent().map(Path::to_path_buf))
                    .unwrap_or_default()
            }
            DebugRequest::Attach { .. } => {
                config.check_attach_options()?;
                PathBuf::new()
            }
        };
        let (program, args, adapter_id, arguments) = match adapter {
            Adapter::Lldb(path) => (
                path,
                Vec::new(),
                "lldb-dap",
                match &config.request {
                    DebugRequest::Launch { program, args } => serde_json::json!({
                        "name": config.name,
                        "program": program,
                        "args": args,
                        "cwd": cwd,
                        // A list of `NAME=value`.
                        "env": config.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>(),
                        "stopOnEntry": false,
                    }),
                    DebugRequest::Attach { process_id } => serde_json::json!({ "pid": process_id }),
                    DebugRequest::Module { .. }
                    | DebugRequest::Connect { .. }
                    | DebugRequest::Page { .. } => {
                        unreachable!("modules, endpoints and pages are refused above")
                    }
                },
            ),
            // GDB's documented DAP launch and attach arguments.
            Adapter::Gdb(path) => (
                path,
                vec!["-i=dap".to_owned(), "-q".into()],
                "gdb",
                match &config.request {
                    DebugRequest::Launch { program, args } => serde_json::json!({
                        "program": program,
                        "args": args,
                        "cwd": cwd,
                        // An object of name to value.
                        "env": config.env,
                        "stopAtBeginningOfMainSubprogram": false,
                    }),
                    DebugRequest::Attach { process_id } => serde_json::json!({ "pid": process_id }),
                    DebugRequest::Module { .. }
                    | DebugRequest::Connect { .. }
                    | DebugRequest::Page { .. } => {
                        unreachable!("modules, endpoints and pages are refused above")
                    }
                },
            ),
        };
        Ok(LaunchPlan {
            adapter: Invocation {
                program,
                args,
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: adapter_id.into(),
            adapter_version,
            arguments,
            request: config.request.clone(),
            cwd,
            // Both read locals from memory and debug information; their
            // pretty printers run in the debugger, never in the program.
            locals_without_side_effects: true,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::prelude::ResolvedTools;

    fn config(tools: ResolvedTools, program: PathBuf) -> DebugConfig {
        DebugConfig {
            env: Default::default(),
            cwd: None,
            name: "app".into(),
            project: None,
            request: DebugRequest::Launch {
                program,
                args: vec!["--x".into()],
            },
            toolchain: None,
            tools,
            adapter: None,
        }
    }

    #[test]
    fn lldb_dap_is_preferred_and_gdb_needs_dap_support() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("app");
        std::fs::write(&program, b"").unwrap();
        let mut tools = ResolvedTools::new();
        tools.push("gdb", PathBuf::from("/usr/bin/gdb"), "12.1, system");
        let err = NativeDebug::new()
            .debug_plan(&config(tools.clone(), program.clone()))
            .unwrap_err();
        assert!(err.to_string().contains("older than 14"), "{err}");

        tools.push("gdb", PathBuf::from("/opt/gdb/bin/gdb"), "15.1, system");
        let plan = NativeDebug::new()
            .debug_plan(&config(tools.clone(), program.clone()))
            .unwrap();
        assert_eq!(plan.adapter_id, "gdb");
        assert_eq!(plan.adapter.program, PathBuf::from("/opt/gdb/bin/gdb"));
        assert_eq!(plan.adapter.args, ["-i=dap", "-q"]);
        assert_eq!(plan.arguments["args"][0], "--x");

        // A named adapter that is missing is refused, not replaced.
        let named = |tools: &ResolvedTools, name: &str| {
            NativeDebug::new().debug_plan(&DebugConfig {
                adapter: Some(name.into()),
                ..config(tools.clone(), program.clone())
            })
        };
        let err = named(&tools, "lldb-dap").unwrap_err();
        assert!(err.to_string().contains("lldb-dap was not found"), "{err}");
        tools.push("lldb-dap", PathBuf::from("/usr/bin/lldb-dap"), "18, system");
        assert_eq!(named(&tools, "gdb").unwrap().adapter_id, "gdb");
        assert_eq!(named(&tools, "lldb-dap").unwrap().adapter_id, "lldb-dap");
        let plan = NativeDebug::new()
            .debug_plan(&config(tools, program))
            .unwrap();
        assert_eq!(plan.adapter_id, "lldb-dap");
        assert_eq!(plan.cwd, dir.path());
    }

    #[test]
    fn a_program_that_was_not_built_is_refused() {
        let mut tools = ResolvedTools::new();
        tools.push("lldb-dap", PathBuf::from("/usr/bin/lldb-dap"), "18");
        assert!(
            NativeDebug::new()
                .debug_plan(&config(tools, PathBuf::from("build/app")))
                .is_err()
        );
    }
}
