//! The editor core as host of the AI subsystem.
//!
//! `ide-ai` defines what it may ask ([`AiHost`]); the core answers from its
//! canonical state. The AI side receives plain data, never a file or
//! process handle, and every answer reflects the workspace trust and
//! sharing permission at the moment it is asked.

use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};
use ide_ai::permission::WorkspaceScope;

use crate::Ide;
use crate::documents::DocumentId;
use crate::trust::Permission;

impl AiHost for Ide {
    fn ai_scope(&self) -> Option<WorkspaceScope> {
        self.workspace().map(|w| WorkspaceScope {
            root: w.root().to_path_buf(),
            epoch: self.permission_epoch(),
        })
    }

    fn sharing_allowed(&self) -> Result<(), HostError> {
        if self.workspace().is_none() {
            return Err(HostError::NoWorkspace);
        }
        self.authorize(Permission::ExternalSharing)
            .map(|_| ())
            .map_err(HostError::Denied)
    }

    fn ai_context(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        self.sharing_allowed()?;
        match request {
            ContextRequest::Selection { document } => {
                let id = DocumentId(*document);
                let doc = self
                    .document(id)
                    .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
                let text = self
                    .selected_text(id)
                    .ok_or_else(|| HostError::Unavailable("select some text first".into()))?;
                Ok(ContextItem {
                    file_name: Some(doc.file_name()),
                    path: Some(doc.path.clone()),
                    language: self.language_status(id).language,
                    text,
                    revision: doc.revision().0,
                })
            }
            ContextRequest::TaskResult { run } => {
                let snapshot = self
                    .task_result_snapshot(crate::tasks::RunId(*run))
                    .ok_or_else(|| HostError::Unavailable("that task run is gone".into()))?;
                if self
                    .workspace()
                    .is_none_or(|w| w.root() != snapshot.workspace)
                {
                    return Err(HostError::Unavailable(
                        "the task ran in another folder".into(),
                    ));
                }
                Ok(ContextItem {
                    file_name: Some(format!("task: {}", snapshot.task)),
                    path: None,
                    language: "task-result".into(),
                    text: snapshot.to_text(),
                    revision: *run,
                })
            }
            ContextRequest::Projects => {
                let crate::ProjectsState::Ready(report) = self.projects() else {
                    return Err(HostError::Unavailable(
                        "projects have not been discovered yet".into(),
                    ));
                };
                Ok(ContextItem {
                    file_name: Some("projects".into()),
                    path: None,
                    language: "project-graph".into(),
                    text: self.project_graph_text(report),
                    revision: self.permission_epoch(),
                })
            }
        }
    }
}

impl Ide {
    /// Plain-text project graph for a model prompt. Paths are relative to
    /// the workspace root.
    fn project_graph_text(&self, report: &ide_languages::provider::DiscoveryReport) -> String {
        use std::fmt::Write as _;
        let root = self.workspace().map(|w| w.root().to_path_buf());
        let relative = |path: &std::path::Path| -> String {
            root.as_deref()
                .and_then(|r| path.strip_prefix(r).ok())
                .map(|p| p.display().to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| ".".into())
        };
        // A chosen toolchain may live outside the workspace (a home folder,
        // a system path); only paths inside it are shared.
        let scoped = |path: &std::path::Path| -> String {
            root.as_deref()
                .and_then(|r| path.strip_prefix(r).ok())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(a path outside the workspace)".into())
        };
        let mut out = String::new();
        for project in &report.projects {
            let _ = writeln!(
                out,
                "Project {} ({}) at {}",
                project.id,
                project.language,
                relative(&project.root)
            );
            for target in &project.targets {
                let package = target
                    .package
                    .as_deref()
                    .map(|p| format!(" in {p}"))
                    .unwrap_or_default();
                let _ = writeln!(out, "  target {:?} {}{package}", target.kind, target.name);
                if !target.frameworks.is_empty() {
                    let _ = writeln!(out, "    frameworks: {}", target.frameworks.join(", "));
                }
                if !target.references.is_empty() {
                    let _ = writeln!(out, "    references: {}", target.references.join(", "));
                }
                for note in &target.unresolved {
                    let _ = writeln!(out, "    unresolved: {note}");
                }
            }
            if let Some(status) = self.toolchain_status(&project.id) {
                let _ = writeln!(
                    out,
                    "  toolchain: {}",
                    match status {
                        Ok(ide_languages::provider::ToolchainStatus::Found {
                            name,
                            version,
                            ..
                        }) => {
                            format!("{name} {}", version.unwrap_or_default())
                        }
                        Ok(ide_languages::provider::ToolchainStatus::Missing {
                            name,
                            guidance,
                        }) => {
                            // Guidance may name the chosen path; it is shared
                            // only in its workspace-relative form.
                            match &project.toolchain {
                                Some(chosen) => format!(
                                    "{name} missing: {}",
                                    guidance
                                        .replace(&chosen.display().to_string(), &scoped(chosen))
                                ),
                                None => format!("{name} missing: {guidance}"),
                            }
                        }
                        Err(err) => format!("unknown ({err})"),
                    }
                );
            }
            if let Some(chosen) = &project.toolchain {
                let _ = writeln!(out, "  selected toolchain: {}", scoped(chosen));
            }
            for task in self
                .task_configs()
                .iter()
                .filter(|t| t.project.as_deref() == Some(project.id.as_str()))
            {
                let _ = writeln!(
                    out,
                    "  task {} ({:?}): {}",
                    task.id, task.action, task.label
                );
            }
        }
        if report.truncated {
            out.push_str("(the workspace listing was truncated)\n");
        }
        if out.is_empty() {
            out.push_str("No projects were discovered.\n");
        }
        out
    }
}

impl DocumentId {
    /// The id as the AI host interface carries it.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}
