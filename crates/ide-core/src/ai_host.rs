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
        }
    }
}

impl DocumentId {
    /// The id as the AI host interface carries it.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}
