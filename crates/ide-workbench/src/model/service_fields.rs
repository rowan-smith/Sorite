//! What a person fills in in the Services window (DS-011): the fields an
//! action needs before it is asked about, and how a file of the workspace
//! is read. The service declares the fields; the core checks them again.

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::contracts::{NodeId, RunFieldKind, ServiceConnectionId, ServiceRunField};
use ide_core::services::ServiceFileView;

/// What the filled-in form is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// Asking for an action.
    Action {
        connection: ServiceConnectionId,
        action: String,
        nodes: Vec<NodeId>,
    },
    /// Keeping how a file is read, in the person's own settings.
    File { service: String, file: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldsForm {
    pub purpose: Purpose,
    pub title: String,
    /// What it is about, under the title.
    pub about: String,
    /// The button that goes on.
    pub button: String,
    pub fields: Vec<ServiceRunField>,
    pub values: BTreeMap<String, String>,
    pub error: Option<String>,
}

impl FieldsForm {
    /// How `file` is read, as the person chose it last.
    pub fn of_file(service: &str, file: &ServiceFileView) -> Option<Self> {
        (!file.kind.fields.is_empty()).then(|| Self {
            purpose: Purpose::File {
                service: service.to_owned(),
                file: file.file.id.clone(),
            },
            title: format!("{} settings", file.kind.title),
            about: file.path.display().to_string(),
            button: "Save".into(),
            fields: file.kind.fields.clone(),
            values: file.settings.clone(),
            error: None,
        })
    }

    /// A field that has to be filled in and is not.
    pub fn missing(&self) -> Option<&ServiceRunField> {
        self.fields
            .iter()
            .find(|f| f.required && self.values.get(&f.id).is_none_or(|v| v.trim().is_empty()))
    }

    /// Go on with what was filled in. `false`: the form stays, with the
    /// reason.
    pub fn submit(&mut self, ide: &mut Ide) -> bool {
        self.error = self.missing().map(|f| format!("{} is needed.", f.title));
        if self.error.is_some() {
            return false;
        }
        let done = match &self.purpose {
            Purpose::Action {
                connection,
                action,
                nodes,
            } => {
                let input = filled(&self.fields, &self.values);
                ide.service_invoke_with(*connection, action, nodes, &input)
                    .map(|_| ())
                    .map_err(|err| super::services::refusal(&err))
            }
            Purpose::File { service, file } => {
                ide.service_choose_for_file(service, file, &self.values)
            }
        };
        self.error = done.err();
        self.error.is_none()
    }
}

/// What was filled in, without what was left empty.
fn filled(
    fields: &[ServiceRunField],
    values: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    fields
        .iter()
        .filter_map(|f| {
            let value = values.get(&f.id)?;
            // Lines keep what was typed: a space there can be meant.
            let value = match f.kind {
                RunFieldKind::Lines => value.as_str(),
                _ => value.trim(),
            };
            (!value.trim().is_empty()).then(|| (f.id.clone(), value.to_owned()))
        })
        .collect()
}
