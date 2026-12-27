//! Adding, changing and allowing connections to services (DS-004, ADR
//! 0068): the form a person fills in, what the permission question says
//! and what a connection's own page shows. The core checks every value and
//! every permission; this only says what to show.

use std::collections::{BTreeMap, BTreeSet};

use ide_core::Ide;
use ide_core::contracts::{
    ConnectionFieldKind, ExecutionTarget, ServiceClass, ServiceConnectionField,
    ServiceConnectionId, ServiceConnectionKind, ServiceSignIns,
};
use ide_core::services::{
    AccessRequest, ConnectionDraft, ConnectionState, ConnectionView, REMOTE_REFUSED,
    ServiceSuggestion,
};

/// A service and one way to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub service: String,
    pub service_title: String,
    pub kind: ServiceConnectionKind,
    /// Why it cannot be chosen.
    pub refused: Option<String>,
}

impl Way {
    pub fn title(&self) -> String {
        format!("{}: {}", self.service_title, self.kind.title)
    }
}

/// Everything that can be added, in the order the extensions declare it.
pub fn ways(ide: &Ide) -> Vec<Way> {
    let mut out = Vec::new();
    for k in ide.service_kinds() {
        for kind in &k.descriptor.connection_kinds {
            out.push(Way {
                service: k.descriptor.id.as_str().to_owned(),
                service_title: k.descriptor.title.clone(),
                kind: kind.clone(),
                refused: k
                    .off
                    .clone()
                    .or_else(|| kind.remote.then(|| REMOTE_REFUSED.to_owned())),
            });
        }
    }
    out
}

/// The form for a new or an existing connection.
pub struct ConnectionForm {
    /// The connection that is changed; `None` adds one.
    pub editing: Option<ServiceConnectionId>,
    pub ways: Vec<Way>,
    pub way: usize,
    pub name: String,
    pub values: BTreeMap<String, String>,
    /// What was typed in secret fields. Left empty, a kept one stays.
    pub secrets: BTreeMap<String, String>,
    /// Secret fields that have a value already.
    pub kept: BTreeSet<String>,
    /// Kept values to forget.
    pub forget: BTreeSet<String>,
    pub error: Option<String>,
}

impl std::fmt::Debug for ConnectionForm {
    /// Without what was typed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionForm")
            .field("editing", &self.editing)
            .field("way", &self.way)
            .finish_non_exhaustive()
    }
}

impl ConnectionForm {
    /// A new connection; `None` when nothing can be added.
    pub fn add(ide: &Ide) -> Option<Self> {
        let ways = ways(ide);
        let way = ways.iter().position(|w| w.refused.is_none())?;
        Some(Self {
            editing: None,
            name: ways[way].service_title.clone(),
            ways,
            way,
            values: BTreeMap::new(),
            secrets: BTreeMap::new(),
            kept: BTreeSet::new(),
            forget: BTreeSet::new(),
            error: None,
        })
    }

    pub fn edit(ide: &Ide, c: &ConnectionView) -> Option<Self> {
        let ways: Vec<Way> = ways(ide)
            .into_iter()
            .filter(|w| w.service == c.kind.id.as_str())
            .collect();
        let way = ways.iter().position(|w| w.kind.id == c.connection_kind)?;
        Some(Self {
            editing: Some(c.id),
            name: c.name.clone(),
            ways,
            way,
            values: (*c.settings).clone(),
            secrets: BTreeMap::new(),
            kept: c.secrets.clone(),
            forget: BTreeSet::new(),
            error: None,
        })
    }

    /// A new connection filled in with what a folder suggests. The person
    /// reads and saves it like any other.
    pub fn suggested(ide: &Ide, s: &ServiceSuggestion) -> Option<Self> {
        let mut form = Self::add(ide)?;
        form.way = form
            .ways
            .iter()
            .position(|w| w.service == s.service && w.kind.id == s.connection_kind)?;
        form.name.clone_from(&s.name);
        form.values.clone_from(&s.settings);
        Some(form)
    }

    pub fn fields(&self) -> &[ServiceConnectionField] {
        &self.ways[self.way].kind.fields
    }

    /// Choose another way. What was typed for the other fields goes.
    pub fn choose(&mut self, way: usize) {
        if way == self.way || self.ways.get(way).is_none_or(|w| w.refused.is_some()) {
            return;
        }
        if self.name == self.ways[self.way].service_title {
            self.name.clone_from(&self.ways[way].service_title);
        }
        self.way = way;
        let fields: BTreeSet<String> = self.fields().iter().map(|f| f.id.clone()).collect();
        self.values.retain(|k, _| fields.contains(k));
        self.secrets.clear();
        self.kept.clear();
        self.error = None;
    }

    fn draft(&self) -> ConnectionDraft {
        let way = &self.ways[self.way];
        let mut secrets = BTreeMap::new();
        for f in &way.kind.fields {
            if f.kind != ConnectionFieldKind::Secret {
                continue;
            }
            if let Some(typed) = self.secrets.get(&f.id).filter(|t| !t.is_empty()) {
                secrets.insert(f.id.clone(), Some(typed.clone()));
            } else if self.forget.contains(&f.id) {
                secrets.insert(f.id.clone(), None);
            }
        }
        ConnectionDraft {
            service: way.service.clone(),
            connection_kind: way.kind.id.clone(),
            name: self.name.clone(),
            settings: self.values.clone(),
            secrets,
        }
    }

    /// A required field that is empty.
    pub fn missing(&self) -> Option<&ServiceConnectionField> {
        self.fields().iter().find(|f| {
            f.required
                && match f.kind {
                    ConnectionFieldKind::Secret => {
                        self.secrets.get(&f.id).is_none_or(String::is_empty)
                            && (!self.kept.contains(&f.id) || self.forget.contains(&f.id))
                    }
                    _ => self.values.get(&f.id).is_none_or(|v| v.trim().is_empty()),
                }
        })
    }

    /// Save it. On an error the form stays, with the reason.
    pub fn save(&mut self, ide: &mut Ide) -> Option<ServiceConnectionId> {
        if let Some(f) = self.missing() {
            self.error = Some(format!("{} is needed.", f.title));
            return None;
        }
        match ide.save_service_connection(self.editing, &self.draft()) {
            Ok(id) => Some(id),
            Err(why) => {
                self.error = Some(why);
                None
            }
        }
    }
}

/// The form for signing in to one place a service goes to.
pub struct SignInForm {
    pub connection: ServiceConnectionId,
    pub words: ServiceSignIns,
    /// The place is there already and only how one signs in changes.
    pub changes: bool,
    pub place: String,
    pub user: String,
    pub secret: String,
    pub error: Option<String>,
}

impl std::fmt::Debug for SignInForm {
    /// Without the secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInForm")
            .field("connection", &self.connection)
            .field("place", &self.place)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl SignInForm {
    /// `None`: the service needs no signing in, or the place is gone.
    pub fn new(c: &ConnectionView, place: Option<&str>) -> Option<Self> {
        let user = match place {
            Some(place) => c.sign_ins.get(place)?.clone(),
            None => String::new(),
        };
        Some(Self {
            connection: c.id,
            words: c.kind.sign_ins.clone()?,
            changes: place.is_some(),
            place: place.unwrap_or_default().to_owned(),
            user,
            secret: String::new(),
            error: None,
        })
    }

    /// Keep it. On an error the form stays, with the reason.
    pub fn save(&mut self, ide: &mut Ide) -> bool {
        let w = &self.words;
        let empty = [
            (&self.place, &w.place),
            (&self.user, &w.user),
            (&self.secret, &w.secret),
        ];
        if let Some((_, title)) = empty.into_iter().find(|(v, _)| v.trim().is_empty()) {
            self.error = Some(format!("{title} is needed."));
            return false;
        }
        let done = ide.service_sign_in(self.connection, &self.place, &self.user, &self.secret);
        self.error = done.err().map(|why| format!("{why}."));
        self.error.is_none()
    }
}

/// A class as the person reads it: a name, and what it lets Sorite do.
pub fn class_words(class: ServiceClass) -> (&'static str, &'static str) {
    match class {
        ServiceClass::Inspect => (
            "Look",
            "Read what is there: names, states, details, logs and measurements.",
        ),
        ServiceClass::Operate => (
            "Change",
            "Start, stop and change things when you ask for it.",
        ),
        ServiceClass::Destroy => ("Remove", "Remove things for good. You are asked each time."),
        ServiceClass::Execute => (
            "Run code",
            "Run commands inside the service. You are asked each time.",
        ),
    }
}

/// Where a connection is reached from.
pub fn target_words(target: &ExecutionTarget) -> String {
    match target {
        ExecutionTarget::Local => "This computer".into(),
        ExecutionTarget::Named { id } => id.to_string(),
        _ => "Another computer".into(),
    }
}

/// The facts a permission is about.
pub fn request_facts(r: &AccessRequest) -> Vec<(&'static str, String)> {
    vec![
        ("Service", r.service.clone()),
        (
            "Leads to",
            r.endpoint
                .clone()
                .unwrap_or_else(|| "The extension cannot say".into()),
        ),
        ("Reached from", target_words(&r.target)),
    ]
}

/// What a connection's own page lists.
pub fn facts(c: &ConnectionView) -> Vec<(String, String)> {
    let mut out = vec![("Status".to_owned(), state_words(&c.state))];
    let kind = c.kind.connection_kind(&c.connection_kind);
    out.push((
        "Service".to_owned(),
        match kind {
            Some(k) => format!("{}: {}", c.kind.title, k.title),
            None => c.kind.title.clone(),
        },
    ));
    for f in kind.map(|k| k.fields.as_slice()).unwrap_or_default() {
        let value = match f.kind {
            ConnectionFieldKind::Secret => c
                .secrets
                .contains(&f.id)
                .then(|| "In the credential store".to_owned()),
            ConnectionFieldKind::Choice => c.settings.get(&f.id).map(|v| {
                f.values
                    .iter()
                    .find(|x| x.id == *v)
                    .map_or_else(|| v.clone(), |x| x.title.clone())
            }),
            ConnectionFieldKind::Text => c.settings.get(&f.id).cloned(),
        };
        if let Some(value) = value {
            out.push((f.title.clone(), value));
        }
    }
    if let Some(access) = &c.access {
        out.push((
            "Leads to".to_owned(),
            access
                .endpoint
                .clone()
                .unwrap_or_else(|| "The extension cannot say".into()),
        ));
    }
    out.push(("Reached from".to_owned(), target_words(&c.target)));
    match &c.tested {
        Some(Ok(what)) => out.push(("Last test".to_owned(), format!("It answered: {what}"))),
        Some(Err(why)) => out.push(("Last test".to_owned(), format!("It failed: {why}"))),
        None => {}
    }
    out
}

pub fn state_words(state: &ConnectionState) -> String {
    match state {
        ConnectionState::Idle => "Not connected".into(),
        ConnectionState::Disconnected => "You disconnected it".into(),
        ConnectionState::Connecting => "Connecting".into(),
        ConnectionState::Connected(what) => format!("Connected to {what}"),
        ConnectionState::NeedsAccess(why) | ConnectionState::Unavailable(why) => why.clone(),
    }
}

/// A suggestion in words.
pub fn suggestion_words(s: &ServiceSuggestion) -> String {
    let folder = s
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match &s.problem {
        None => format!("{folder} suggests {}", s.name),
        Some(why) => format!(
            "{folder} suggests {}, but it cannot be added: {why}",
            s.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    fn ide() -> (tempfile::TempDir, Ide) {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        ide.turn_off_bundled_services();
        ide.register_synthetic_service();
        (dir, ide)
    }

    #[test]
    fn a_form_adds_changes_and_explains() {
        let (_dir, mut ide) = ide();
        let mut form = ConnectionForm::add(&ide).unwrap();
        assert_eq!(form.name, "Example farm");
        let far = form.ways.iter().position(|w| w.kind.remote).unwrap();
        assert_eq!(form.ways[far].refused.as_deref(), Some(REMOTE_REFUSED));
        let before = form.way;
        form.choose(far);
        assert_eq!(form.way, before, "it cannot be chosen");
        let address = form
            .ways
            .iter()
            .position(|w| w.kind.id == "address")
            .unwrap();
        form.choose(address);
        assert_eq!(form.save(&mut ide), None);
        assert_eq!(form.error.as_deref(), Some("Address is needed."));
        form.values.insert("address".into(), "farm.example".into());
        form.name = "Farm".into();
        let id = form.save(&mut ide).unwrap();

        let c = ide.service_connections().remove(0);
        assert_eq!(c.id, id);
        let facts = facts(&c);
        assert!(facts.contains(&("Address".into(), "farm.example".into())));
        assert!(!facts.iter().any(|(k, _)| k == "Token" || k == "Leads to"));

        let mut form = ConnectionForm::edit(&ide, &c).unwrap();
        assert_eq!(form.values["address"], "farm.example");
        form.name = "Orchard".into();
        assert_eq!(form.save(&mut ide), Some(id));
        assert_eq!(ide.service_connections()[0].name, "Orchard");
        assert_eq!(ide.service_connections().len(), 1);
    }

    #[test]
    fn nothing_is_added_when_no_service_can_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        ide.turn_off_bundled_services();
        assert!(ConnectionForm::add(&ide).is_none());
        ide.register_service_kind(ide_core::services::synthetic::descriptor())
            .unwrap();
        assert!(ConnectionForm::add(&ide).is_none(), "it has no provider");
    }
}
