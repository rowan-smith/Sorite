//! Services an extension declares (format 6, DS-002, ADR 0067): what kinds
//! of resources there are, how they are reached and what can be done with
//! them. Data only. The code that answers for a service is compiled into
//! Sorite and named by the service's full id; declaring a service here
//! neither runs nor reaches anything.

use ide_contracts::{
    QualifiedId, ServiceAction, ServiceConnectionKind, ServiceFacet, ServiceFileKind,
    ServiceKindDescriptor, ServiceMetric, ServiceProgram, ServiceResourceKind, ServiceRunType,
    ServiceSignIns, ServiceStream,
};
use serde::Deserialize;

use crate::manifest::{COMMAND_ICONS, Manifest};

/// Most services one extension declares.
pub const MAX_SERVICES: usize = 8;

/// `[[contributes.services]]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceContribution {
    pub id: String,
    pub title: String,
    /// One of [`COMMAND_ICONS`].
    #[serde(default)]
    pub icon: Option<String>,
    /// How a service of this kind is reached.
    pub connection_kinds: Vec<ServiceConnectionKind>,
    pub resource_kinds: Vec<ServiceResourceKind>,
    #[serde(default)]
    pub actions: Vec<ServiceAction>,
    #[serde(default)]
    pub facets: Vec<ServiceFacet>,
    /// The service narrows its own answers to the filter's text.
    #[serde(default)]
    pub filters_text: bool,
    /// Text a resource keeps writing.
    #[serde(default)]
    pub streams: Vec<ServiceStream>,
    /// Numbers a resource has over time.
    #[serde(default)]
    pub metrics: Vec<ServiceMetric>,
    /// What somebody who may use it can do to the computer it runs on.
    #[serde(default)]
    pub access_note: Option<String>,
    /// The program Sorite runs for the service, and what for.
    #[serde(default)]
    pub program: Option<ServiceProgram>,
    /// What a run configuration can start in it.
    #[serde(default)]
    pub run_types: Vec<ServiceRunType>,
    /// Files of the workspace that describe its resources.
    #[serde(default)]
    pub files: Vec<ServiceFileKind>,
    /// Places it goes to by itself that want to know who asks.
    #[serde(default)]
    pub sign_ins: Option<ServiceSignIns>,
}

impl ServiceContribution {
    /// The service as the host registers it, or `None` when its id cannot
    /// be part of a full id (reported by validation).
    pub fn descriptor(&self, extension: &str) -> Option<ServiceKindDescriptor> {
        Some(ServiceKindDescriptor {
            id: QualifiedId::parse(&format!("{extension}/{}", self.id)).ok()?,
            title: self.title.clone(),
            icon: self.icon.clone(),
            connection_kinds: self.connection_kinds.clone(),
            resource_kinds: self.resource_kinds.clone(),
            actions: self.actions.clone(),
            facets: self.facets.clone(),
            filters_text: self.filters_text,
            streams: self.streams.clone(),
            metrics: self.metrics.clone(),
            access_note: self.access_note.clone(),
            program: self.program.clone(),
            run_types: self.run_types.clone(),
            files: self.files.clone(),
            sign_ins: self.sign_ins.clone(),
        })
    }
}

/// Problems of the declared services: key path, id and message. Ids and
/// duplicates are checked with every other kind's.
pub(crate) fn problems(m: &Manifest) -> Vec<(String, String, String)> {
    let services = &m.contributes.services;
    let mut out = Vec::new();
    if services.len() > MAX_SERVICES {
        out.push((
            "contributes.services".to_owned(),
            String::new(),
            format!("at most {MAX_SERVICES} services"),
        ));
    }
    for (i, s) in services.iter().take(MAX_SERVICES).enumerate() {
        let path = format!("contributes.services.{i}");
        let mut bad = |at: String, message: String| {
            out.push((format!("{path}.{at}"), s.id.clone(), message));
        };
        if s.connection_kinds.is_empty() {
            bad("connection_kinds".into(), "at least one".into());
        }
        let icons = std::iter::once(("icon".to_owned(), &s.icon))
            .chain(
                s.resource_kinds
                    .iter()
                    .enumerate()
                    .map(|(j, k)| (format!("resource_kinds.{j}.icon"), &k.icon)),
            )
            .chain(
                s.actions
                    .iter()
                    .enumerate()
                    .map(|(j, a)| (format!("actions.{j}.icon"), &a.icon)),
            );
        for (at, icon) in icons {
            if let Some(icon) = icon
                && !COMMAND_ICONS.contains(&icon.as_str())
            {
                bad(at, format!("unknown icon `{icon}`"));
            }
        }
        if let Some(d) = s.descriptor(&m.id) {
            for (at, message) in d.problems() {
                bad(at, message);
            }
        }
    }
    out
}
