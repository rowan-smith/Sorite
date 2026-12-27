//! The part of the configuration editor for something in a service
//! (DS-005): what can be chosen, from what the service declares, and what
//! is wrong with what was. The core checks the same again before anything
//! starts; nothing here knows what a service is for.

use ide_core::Ide;
use ide_core::contracts::{NodeId, RunFieldKind, ServiceConnectionId, ServiceRunField};
use ide_core::runconfig::{Issue, RunConfiguration, ServiceRun, Severity, Until};

/// Resources offered for an action at once.
const MAX_OFFERED: usize = 200;

/// What the form offers for a service configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceForm {
    /// Every choice is an id and how it is shown.
    pub services: Vec<(String, String)>,
    pub connections: Vec<(String, String)>,
    /// What it can start and do: see [`does`].
    pub does: Vec<(String, String)>,
    /// What the person fills in for what it starts.
    pub fields: Vec<ServiceRunField>,
    /// For an action: resources that Services shows now.
    pub resources: Vec<(String, String)>,
}

/// What a configuration does, as one choice: `run:<type>` or
/// `action:<action>`.
pub fn does(service: &ServiceRun) -> String {
    match (&service.run, &service.action) {
        (Some(run), _) => format!("run:{run}"),
        (None, Some(action)) => format!("action:{action}"),
        (None, None) => String::new(),
    }
}

/// Choose what it does. What was filled in for something else goes.
pub fn set_does(service: &mut ServiceRun, choice: &str) {
    if does(service) == choice {
        return;
    }
    service.settings.clear();
    service.run = choice.strip_prefix("run:").map(str::to_owned);
    service.action = choice.strip_prefix("action:").map(str::to_owned);
    if service.action.is_none() {
        service.resources.clear();
        service.until = Until::Done;
    }
}

/// Choose the service: nothing of another one fits it.
pub fn set_service(service: &mut ServiceRun, id: &str) {
    if service.service != id {
        *service = ServiceRun {
            service: id.to_owned(),
            ..ServiceRun::default()
        };
    }
}

/// What can be chosen for `service` now.
pub fn form(ide: &Ide, service: &ServiceRun) -> ServiceForm {
    let kinds = ide.service_kinds();
    let mut form = ServiceForm {
        services: kinds
            .iter()
            // One that is off stays only where it was chosen before.
            .filter(|k| k.off.is_none() || k.descriptor.id.as_str() == service.service)
            .filter(|k| !k.descriptor.run_types.is_empty())
            .map(|k| (k.descriptor.id.to_string(), k.descriptor.title.clone()))
            .collect(),
        ..ServiceForm::default()
    };
    let Some(kind) = kinds
        .iter()
        .find(|k| k.descriptor.id.as_str() == service.service)
        .map(|k| &k.descriptor)
    else {
        return form;
    };
    let connections: Vec<_> = ide
        .service_connections()
        .into_iter()
        .filter(|c| c.kind.id == kind.id)
        .collect();
    form.connections
        .push((String::new(), "The only one there is".into()));
    form.connections
        .extend(connections.iter().map(|c| (c.name.clone(), c.name.clone())));
    form.does.extend(
        kind.run_types
            .iter()
            .map(|r| (format!("run:{}", r.id), format!("Start: {}", r.title))),
    );
    // What asks first cannot be part of a run.
    form.does.extend(
        kind.actions
            .iter()
            .filter(|a| !a.needs_confirmation() && a.may_need.is_empty())
            .map(|a| (format!("action:{}", a.id), a.title.clone())),
    );
    if let Some(run) = service.run.as_ref().and_then(|r| kind.run_type(r)) {
        form.fields = run.fields.clone();
    }
    if let Some(action) = service.action.as_ref().and_then(|a| kind.action(a)) {
        let mut chosen = connections.iter().filter(|c| match &service.connection {
            Some(name) => c.name == *name,
            None => true,
        });
        if let (Some(c), None) = (chosen.next(), chosen.next()) {
            resources(ide, c.id, None, &action.kinds, &mut form.resources);
            form.resources
                .retain(|(id, _)| !service.resources.contains(id));
        }
    }
    form
}

/// The resources of these kinds that were read already.
fn resources(
    ide: &Ide,
    id: ServiceConnectionId,
    parent: Option<&NodeId>,
    kinds: &[String],
    out: &mut Vec<(String, String)>,
) {
    let Some(list) = ide.service_children(id, parent) else {
        return;
    };
    for node in &list.nodes {
        if out.len() >= MAX_OFFERED {
            return;
        }
        if kinds.contains(&node.kind) {
            out.push((node.id.to_string(), node.label.clone()));
        }
        if Some(&node.id) != parent {
            resources(ide, id, Some(&node.id), kinds, out);
        }
    }
}

/// Whether a field is on.
pub fn is_on(service: &ServiceRun, field: &ServiceRunField) -> bool {
    field.kind == RunFieldKind::Flag && service.settings.get(&field.id).is_some_and(|v| v == "true")
}

/// Fill in a field; an empty value is no value.
pub fn set_field(service: &mut ServiceRun, field: &str, value: &str) {
    if value.is_empty() {
        service.settings.remove(field);
    } else {
        service.settings.insert(field.to_owned(), value.to_owned());
    }
}

/// What the service says is wrong with a configuration.
pub fn issues(ide: &Ide, config: &RunConfiguration) -> Vec<Issue> {
    ide.service_run_problems(config)
        .into_iter()
        .map(|message| Issue {
            id: Some(config.id.clone()),
            severity: Severity::Error,
            message,
        })
        .collect()
}
