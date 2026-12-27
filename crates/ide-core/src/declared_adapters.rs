//! Declared protocol adapters (PF-014): language servers and debug
//! adapters that an extension's manifest names and the user installed.
//!
//! The manifest gives a tool name, arguments and options as data. Before
//! anything starts, the host here:
//!
//! 1. finds the program through the toolchain service: the user's
//!    override for the tool, else the launch `PATH` (absolute entries
//!    only), never a path from the manifest;
//! 2. refuses a program inside an open workspace folder or inside the
//!    extension's own folder;
//! 3. needs the extension's `process.languageServer` or
//!    `process.debugAdapter` grant for this workspace, given in a native
//!    prompt that shows the resolved program, its arguments and that it
//!    runs with the user's full privileges, unsandboxed;
//!    A built-in extension is asked about only when the person wants its
//!    program, and does its own work without it;
//! 4. compares the program's path and identity, and the launch
//!    configuration, with what the user approved. Any change withdraws the
//!    grant, so the extension waits for the user's approval again.
//!
//! The workspace's own permission to run programs is checked by the
//! callers, as for every language server and debugger.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_extensions::{ActiveContributions, AdapterApproval, AdapterContribution, AdapterKind};
use ide_languages::provider::declared::{DeclaredAdapter, DeclaredKind, DeclaredLanguage};
use ide_languages::provider::{ProviderId, ProviderRole};
use ide_process::ExecutableIdentity;

use super::Ide;
use ide_languages::LanguageId;
use ide_languages::lsp::ServerConfig;

/// Why a declared adapter did not start. Every case names what the user
/// can do about it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdapterRefusal {
    #[error("{extension}: no active extension declares `{provider}`")]
    NotDeclared { extension: String, provider: String },
    #[error("{extension} does not hold `{permission}` in this workspace; approve it in Extensions")]
    NotGranted {
        extension: String,
        permission: String,
    },
    #[error(
        "{extension}: the {kind} `{tool}` was not found; install it or set an override for `{tool}` in Development Environment"
    )]
    NotFound {
        extension: String,
        kind: &'static str,
        tool: String,
    },
    #[error("{extension}: `{}` is inside an open workspace folder; Sorite never runs a declared {kind} from the workspace", path.display())]
    InsideWorkspace {
        extension: String,
        kind: &'static str,
        path: PathBuf,
    },
    #[error("{extension}: `{}` is inside the extension's own folder; Sorite never runs a program shipped in an extension", path.display())]
    InsidePackage { extension: String, path: PathBuf },
    #[error("{extension}: {change}; approve the {kind} again in Extensions")]
    Changed {
        extension: String,
        kind: &'static str,
        change: String,
    },
}

/// What the consent prompt shows for one adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterDisclosure {
    pub adapter: String,
    pub kind: AdapterKind,
    pub tool: String,
    /// The program the tool resolves to now, or why it does not.
    pub program: Result<PathBuf, String>,
    pub args: Vec<String>,
    /// Program identity and the launch configuration's digest, when the
    /// program resolved.
    pub identity: Option<String>,
    pub launch: String,
}

impl AdapterDisclosure {
    /// One paragraph for the native prompt.
    pub fn text(&self) -> String {
        let args = if self.args.is_empty() {
            "no arguments".to_owned()
        } else {
            format!(
                "arguments {}",
                self.args
                    .iter()
                    .map(|a| format!("\u{201c}{a}\u{201d}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        match &self.program {
            Ok(path) => format!(
                "Starts {} as a {} with {args}. It runs with your full privileges and is not sandboxed.",
                path.display(),
                self.kind.label()
            ),
            Err(why) => format!(
                "Would start the {} `{}` ({why}); nothing starts until it is found and you approve it.",
                self.kind.label(),
                self.tool
            ),
        }
    }
}

impl Ide {
    /// Register the providers the active extensions declare, replacing the
    /// earlier ones. Returns, per (extension, language, role), the
    /// provider the language should use.
    pub(crate) fn register_declared_adapters(
        &mut self,
        contributions: &ActiveContributions,
    ) -> BTreeMap<(String, String, ProviderRole), ProviderId> {
        self.providers.remove_declared();
        let mut out = BTreeMap::new();
        for contributed in &contributions.adapters {
            let adapter = &contributed.item;
            // A built-in extension works without its programs: one the
            // person did not approve here is not there at all.
            let id = &contributed.extension_id;
            if self.extensions.program_request(id).is_some() {
                continue;
            }
            let warn = |notices: &mut Vec<crate::Notice>, message: String| {
                notices.push(crate::Notice::Warning(format!(
                    "{}: adapter `{}`: {message}",
                    contributed.extension_id, adapter.id
                )));
            };
            let (Ok(provider), Ok(extension)) = (
                ProviderId::parse(&format!("{}/{}", contributed.extension_id, adapter.id)),
                ide_contracts::ExtensionId::parse(&contributed.extension_id),
            ) else {
                warn(&mut self.notices, "not a valid provider id".into());
                continue;
            };
            let languages: Vec<DeclaredLanguage> = contributions
                .languages
                .iter()
                .filter(|l| {
                    l.extension_id == contributed.extension_id
                        && adapter.languages.contains(&l.item.id)
                })
                .map(|l| DeclaredLanguage {
                    id: LanguageId::new(&l.item.id),
                    extensions: l.item.extensions.clone(),
                    file_names: l.item.file_names.clone(),
                })
                .collect();
            let kind = match adapter.kind {
                AdapterKind::LanguageServer => DeclaredKind::LanguageServer,
                AdapterKind::DebugAdapter => DeclaredKind::DebugAdapter,
            };
            let declared = DeclaredAdapter {
                provider: provider.clone(),
                extension,
                kind,
                languages,
                tool: adapter.tool.clone(),
                args: adapter.args.clone(),
                initialization_options: adapter.initialization_options.clone(),
                adapter_type: adapter.adapter_type.clone().unwrap_or_default(),
                launch: adapter.launch.clone(),
            };
            if let Err(err) = self.providers.register(std::sync::Arc::new(declared)) {
                warn(&mut self.notices, err.to_string());
                continue;
            }
            let roles: &[ProviderRole] = match kind {
                DeclaredKind::LanguageServer => &[ProviderRole::Semantic],
                DeclaredKind::DebugAdapter => &[ProviderRole::Project, ProviderRole::Debug],
            };
            for language in &adapter.languages {
                for role in roles {
                    out.insert(
                        (contributed.extension_id.clone(), language.clone(), *role),
                        provider.clone(),
                    );
                }
            }
        }
        out
    }

    /// "third-party, from <extension>" for a server an extension declared.
    pub(crate) fn third_party_label(&self, server_id: &str) -> Option<String> {
        let id = ProviderId::parse(server_id).ok()?;
        if !self.providers.is_declared(&id) {
            return None;
        }
        let (extension, _) = server_id.split_once('/')?;
        let name = self
            .extensions
            .get(extension)
            .and_then(|r| r.manifest.as_ref())
            .map_or(extension, |m| m.name.as_str());
        Some(format!("third-party, from {name}"))
    }

    /// The launch configuration for `server` at `root`: resolved through
    /// the toolchain service and, for a server an extension declared,
    /// checked and filled with the approved program.
    pub(crate) fn launch_config(
        &mut self,
        server: &ServerConfig,
        language: &LanguageId,
        root: &Path,
    ) -> Result<ServerConfig, String> {
        let mut config = self.server_config_for(server, language, root);
        let Ok(id) = ProviderId::parse(&config.id) else {
            return Ok(config);
        };
        if !self.providers.is_declared(&id) {
            return Ok(config);
        }
        let (program, identity) = self.declared_program(&id).map_err(|e| e.to_string())?;
        config.command = program;
        config.approved = Some(identity);
        let root_text = root.to_string_lossy().into_owned();
        for arg in &mut config.args {
            *arg = arg.replace("{root}", &root_text);
        }
        Ok(config)
    }

    /// The adapter `provider` names, with its extension's record index.
    fn declared_adapter(&self, provider: &ProviderId) -> Option<(usize, AdapterContribution)> {
        let (extension, local) = provider.as_str().split_once('/')?;
        self.extensions
            .records()
            .iter()
            .enumerate()
            .filter(|(_, r)| r.id == extension && r.is_active())
            .find_map(|(i, r)| {
                r.manifest
                    .as_ref()?
                    .contributes
                    .adapters
                    .iter()
                    .find(|a| a.id == local)
                    .map(|a| (i, a.clone()))
            })
    }

    /// Find `adapter`'s program for the extension at record `index`.
    fn resolve_declared_tool(
        &self,
        index: usize,
        adapter: &AdapterContribution,
    ) -> Result<PathBuf, AdapterRefusal> {
        let record = &self.extensions.records()[index];
        let extension = record.id.clone();
        let kind = adapter.kind.label();
        let not_found = || AdapterRefusal::NotFound {
            extension: extension.clone(),
            kind,
            tool: adapter.tool.clone(),
        };
        let file = format!("{}{}", adapter.tool, std::env::consts::EXE_SUFFIX);
        // The user's override first (settings, then the view).
        let overridden = crate::session::toolchains::user_overrides(
            &self.settings,
            &self.saved_overrides,
            self.managed_layout(),
        )
        .into_iter()
        .find(|o| o.tool == adapter.tool)
        .map(|o| {
            if o.path.is_dir() {
                o.path.join(&file)
            } else {
                o.path
            }
        });
        let found = match overridden {
            Some(path) => Some(path),
            None => self.launch_environment().find(&adapter.tool),
        };
        let path = found.filter(|p| p.is_file()).ok_or_else(not_found)?;
        let program = crate::workspace::canonicalize(&path).map_err(|_| not_found())?;
        for root in &self.roots {
            let inside = crate::workspace::canonicalize(root.root())
                .is_ok_and(|r| program.starts_with(&r))
                || program.starts_with(root.root());
            if inside {
                return Err(AdapterRefusal::InsideWorkspace {
                    extension,
                    kind,
                    path: program,
                });
            }
        }
        if let Some(ide_extensions::Provenance::Folder { location, .. }) = &record.provenance {
            let package = crate::workspace::canonicalize(location).unwrap_or(location.clone());
            if program.starts_with(&package) {
                return Err(AdapterRefusal::InsidePackage {
                    extension,
                    path: program,
                });
            }
        }
        Ok(program)
    }

    /// What `id`'s adapters would start, for the consent prompt.
    pub fn extension_adapters(&self, id: &str) -> Vec<AdapterDisclosure> {
        let id = id.to_owned();
        let Some(index) = self
            .extensions
            .records()
            .iter()
            .position(|r| r.id == id && r.manifest.is_some())
        else {
            return Vec::new();
        };
        let manifest = self.extensions.records()[index]
            .manifest
            .as_ref()
            .expect("checked");
        manifest
            .contributes
            .adapters
            .iter()
            .map(|adapter| {
                let program = self.resolve_declared_tool(index, adapter);
                let identity = program
                    .as_ref()
                    .ok()
                    .and_then(|p| ExecutableIdentity::of(p).ok())
                    .map(|i| i.to_string());
                AdapterDisclosure {
                    adapter: adapter.id.clone(),
                    kind: adapter.kind,
                    tool: adapter.tool.clone(),
                    program: program.map_err(|e| e.to_string()),
                    args: adapter.args.clone(),
                    identity,
                    launch: adapter.launch_digest(),
                }
            })
            .collect()
    }

    /// Record the programs the user just approved for `install` with its
    /// grant (those that resolved).
    pub(crate) fn approve_adapters(
        &mut self,
        install: &ide_contracts::InstallId,
        disclosures: &[AdapterDisclosure],
    ) {
        let approvals: Vec<AdapterApproval> = disclosures
            .iter()
            .filter_map(|d| {
                Some(AdapterApproval {
                    adapter: d.adapter.clone(),
                    path: d.program.as_ref().ok()?.clone(),
                    identity: d.identity.clone()?,
                    launch: d.launch.clone(),
                })
            })
            .collect();
        let workspace = self.extensions.workspace().to_owned();
        self.extensions
            .grants_mut()
            .approve(install.key(), &workspace, approvals);
    }

    /// The approved program for `provider` and its identity, after every
    /// check in the module description. A changed program or launch
    /// configuration withdraws the extension's grant here.
    pub(crate) fn declared_program(
        &mut self,
        provider: &ProviderId,
    ) -> Result<(PathBuf, String), AdapterRefusal> {
        let extension_of = provider
            .as_str()
            .split_once('/')
            .map_or("", |(e, _)| e)
            .to_owned();
        let Some((index, adapter)) = self.declared_adapter(provider) else {
            return Err(AdapterRefusal::NotDeclared {
                extension: extension_of,
                provider: provider.to_string(),
            });
        };
        let record = &self.extensions.records()[index];
        let extension = record.id.clone();
        let kind = adapter.kind.label();
        let permission = adapter.kind.permission().name();
        let install = record.install.clone();
        let workspace = self.extensions.workspace().to_owned();
        let granted = install.as_ref().is_some_and(|install| {
            self.extensions
                .grants()
                .granted(install.key(), &workspace)
                .is_some_and(|g| g.contains(&permission))
        });
        let Some(install) = install.filter(|_| granted) else {
            return Err(AdapterRefusal::NotGranted {
                extension,
                permission,
            });
        };
        let program = self.resolve_declared_tool(index, &adapter)?;
        let identity = ExecutableIdentity::of(&program)
            .map(|i| i.to_string())
            .map_err(|_| AdapterRefusal::NotFound {
                extension: extension.clone(),
                kind,
                tool: adapter.tool.clone(),
            })?;
        let approval = self
            .extensions
            .grants()
            .approvals(install.key(), &workspace)
            .iter()
            .find(|a| a.adapter == adapter.id)
            .cloned();
        let change = match approval {
            None => Some(format!(
                "the {kind} `{}` has not been approved",
                program.display()
            )),
            Some(a) if a.path != program => Some(format!(
                "`{}` now resolves to {} instead of the approved {}",
                adapter.tool,
                program.display(),
                a.path.display()
            )),
            Some(a) if a.identity != identity => Some(format!(
                "{} changed since it was approved",
                program.display()
            )),
            Some(a) if a.launch != adapter.launch_digest() => {
                Some("its arguments or options changed since they were approved".to_owned())
            }
            Some(_) => None,
        };
        if let Some(change) = change {
            log::warn!("{extension}: {change}; consent withdrawn");
            self.extensions.revoke(&install);
            self.save_extension_identity();
            self.extensions_changed();
            return Err(AdapterRefusal::Changed {
                extension,
                kind,
                change,
            });
        }
        Ok((program, identity))
    }

    /// For a debug launch planned by a declared adapter: put the approved
    /// program in the plan, after the checks of [`Ide::declared_program`].
    pub(crate) fn approve_declared_plan(
        &mut self,
        provider: &ProviderId,
        plan: &mut ide_languages::provider::LaunchPlan,
    ) -> Result<(), String> {
        if !self.providers.is_declared(provider) {
            return Ok(());
        }
        let (program, _) = self.declared_program(provider).map_err(|e| e.to_string())?;
        plan.adapter.program = program;
        Ok(())
    }
}
