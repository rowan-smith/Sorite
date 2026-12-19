//! Contributed editor-area tabs (AW-002, ADR 0080): tabs of a kind the
//! presentation registry lists (`TabTypeDescriptor`) rather than files.
//!
//! A tab is `TabKey::Contributed(ContributedTab)`: a small copyable key
//! (the window's number for the type, and the instance's number), so every
//! generic tab operation (split, move, pin, reorder, close, cycle) works on
//! it with no per-type code. This table keeps what the key stands for: the
//! type id, the instance token the owning service gave, and what the
//! service said about it (title, icon, unsaved state, a reason to confirm
//! closing). An instance whose type is not registered (yet, or any more),
//! or whose service refused or failed, draws a placeholder with the reason.
//!
//! Closing a tab never cancels the service's work: the host only drops the
//! instance here. Nothing is asked of a service for a tab nobody opened.

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::capabilities::CallTicket;
use ide_core::presentation::{
    MAX_TAB_INSTANCES, TabInfo, TabInfoData, TabInstances, TabTypeDescriptor, valid_tab_token,
};

/// Restored placeholders of unregistered tab types kept per window
/// (ADR 0080 amendment, P4-010).
pub const MAX_INERT_UNAVAILABLE: usize = 16;

/// The window's number for a tab type id (interned; never reused while
/// the window lives).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabTypeId(pub u32);

/// One open contributed tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContributedTab {
    pub kind: TabTypeId,
    pub instance: u64,
}

/// What a contributed tab is showing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabState {
    /// Restored with the session (P4-010) and not shown yet: inert. Nothing
    /// is asked of its service until [`ContributedTabs::show`].
    Restored,
    /// Waiting for the service's description (the type's title shows).
    Resolving,
    Ready,
    /// The type is not registered (its extension is off or not installed).
    Unavailable(String),
    /// The service refused or failed to describe it.
    Refused(String),
}

#[derive(Debug, Clone)]
struct Instance {
    token: String,
    /// Shown at least once (a restored tab is not until it is drawn).
    shown: bool,
    state: TabState,
    info: Option<TabInfo>,
    ticket: Option<CallTicket>,
}

/// What a placeholder says instead of the tab's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    pub title: String,
    pub reason: String,
}

/// What a contributed tab shows in its strip and hover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabLabel {
    pub title: String,
    pub icon: Option<String>,
    pub dirty: bool,
    /// For the tooltip: the type's title.
    pub kind: String,
}

/// Why a tab could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    BadToken,
    TooMany(u32),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadToken => f.write_str("a tab's instance is plain text of at most 128 bytes"),
            Self::TooMany(max) => write!(f, "at most {max} tabs of this kind can be open"),
        }
    }
}

/// The window's contributed tabs.
#[derive(Debug, Default)]
pub struct ContributedTabs {
    /// Interned type ids, by [`TabTypeId`].
    types: Vec<String>,
    instances: BTreeMap<ContributedTab, Instance>,
    next: u64,
    /// Descriptions asked for, for tests: proves unopened tabs ask nothing.
    pub requests: u64,
}

impl ContributedTabs {
    fn intern(&mut self, id: &str) -> TabTypeId {
        if let Some(i) = self.types.iter().position(|t| t == id) {
            return TabTypeId(i as u32);
        }
        self.types.push(id.to_owned());
        TabTypeId((self.types.len() - 1) as u32)
    }

    /// The type id of `tab`.
    pub fn type_of(&self, tab: ContributedTab) -> Option<&str> {
        self.types.get(tab.kind.0 as usize).map(String::as_str)
    }

    /// The instance token of `tab`.
    pub fn token_of(&self, tab: ContributedTab) -> Option<&str> {
        self.instances.get(&tab).map(|i| i.token.as_str())
    }

    pub fn state(&self, tab: ContributedTab) -> Option<&TabState> {
        self.instances.get(&tab).map(|i| &i.state)
    }

    /// Open tabs, in key order.
    pub fn open_tabs(&self) -> impl Iterator<Item = ContributedTab> + '_ {
        self.instances.keys().copied()
    }

    /// The tab for instance `token` of type `id`: the open one when there
    /// is one (any one, for a single-instance type), else a new instance.
    /// `descriptor` is the type as registered now, `None` when it is not:
    /// the tab is still opened (a restored tab whose extension is off),
    /// as a placeholder.
    pub fn open(
        &mut self,
        id: &str,
        token: &str,
        descriptor: Option<&TabTypeDescriptor>,
    ) -> Result<ContributedTab, OpenError> {
        if !valid_tab_token(token) {
            return Err(OpenError::BadToken);
        }
        let kind = self.intern(id);
        let single = matches!(descriptor.map(|d| d.instances), Some(TabInstances::Single));
        if let Some((tab, _)) = self
            .instances
            .iter()
            .find(|(t, i)| t.kind == kind && (single || i.token == token))
        {
            return Ok(*tab);
        }
        let max = match descriptor.map(|d| d.instances) {
            Some(TabInstances::Many { max }) => max.min(MAX_TAB_INSTANCES),
            _ => MAX_TAB_INSTANCES,
        };
        let open = self.instances.keys().filter(|t| t.kind == kind).count();
        if open >= max as usize {
            return Err(OpenError::TooMany(max));
        }
        let tab = ContributedTab {
            kind,
            instance: self.next,
        };
        self.next += 1;
        let state = match descriptor {
            None => TabState::Unavailable(unavailable(id)),
            Some(_) => TabState::Resolving,
        };
        self.instances.insert(
            tab,
            Instance {
                token: token.to_owned(),
                shown: true,
                state,
                info: None,
                ticket: None,
            },
        );
        Ok(tab)
    }

    /// Restore instance `token` of type `id` from a saved session as an
    /// inert placeholder: nothing is activated, loaded or asked until the
    /// tab is first shown ([`ContributedTabs::show`]). At most
    /// [`MAX_INERT_UNAVAILABLE`] restored tabs of types that are not
    /// registered are kept; `None` for the rest.
    pub fn open_restored(&mut self, id: &str, token: &str) -> Option<ContributedTab> {
        if !valid_tab_token(token) {
            return None;
        }
        let kind = self.intern(id);
        if let Some((tab, _)) = self
            .instances
            .iter()
            .find(|(t, i)| t.kind == kind && i.token == token)
        {
            return Some(*tab);
        }
        let open = self.instances.keys().filter(|t| t.kind == kind).count();
        if open >= MAX_TAB_INSTANCES as usize {
            return None;
        }
        let tab = ContributedTab {
            kind,
            instance: self.next,
        };
        self.next += 1;
        self.instances.insert(
            tab,
            Instance {
                token: token.to_owned(),
                shown: false,
                state: TabState::Restored,
                info: None,
                ticket: None,
            },
        );
        Some(tab)
    }

    /// Drop restored tabs of types that are not registered beyond
    /// [`MAX_INERT_UNAVAILABLE`] (their extension is off or gone). Returns
    /// the tabs dropped, for the caller to take off the strips.
    pub fn trim_unavailable(&mut self, ide: &Ide) -> Vec<ContributedTab> {
        let mut kept = 0usize;
        let mut dropped = Vec::new();
        for (tab, instance) in &mut self.instances {
            if instance.state != TabState::Restored {
                continue;
            }
            let id = &self.types[tab.kind.0 as usize];
            if ide.presentation().tab_type(id).is_none() {
                kept += 1;
                if kept > MAX_INERT_UNAVAILABLE {
                    dropped.push(*tab);
                } else {
                    instance.state = TabState::Unavailable(unavailable(id));
                }
            }
        }
        for tab in &dropped {
            self.instances.remove(tab);
        }
        dropped
    }

    /// `tab` is being shown: a restored one wakes up and is described.
    pub fn show(&mut self, ide: &mut Ide, tab: ContributedTab) {
        let Some(instance) = self.instances.get_mut(&tab) else {
            return;
        };
        instance.shown = true;
        if instance.state == TabState::Restored {
            instance.state = TabState::Resolving;
            self.resolve(ide);
        }
    }

    /// Ask the services of the open tabs that wait for a description.
    /// Only types with a `describe` query are asked; the rest are ready
    /// with the type's title.
    pub fn resolve(&mut self, ide: &mut Ide) {
        let waiting: Vec<ContributedTab> = self
            .instances
            .iter()
            .filter(|(_, i)| i.state == TabState::Resolving && i.ticket.is_none())
            .map(|(t, _)| *t)
            .collect();
        for tab in waiting {
            let Some(id) = self.type_of(tab).map(str::to_owned) else {
                continue;
            };
            let describes = ide
                .presentation()
                .tab_type(&id)
                .map(|d| d.describe.is_some());
            let Some(instance) = self.instances.get_mut(&tab) else {
                continue;
            };
            match describes {
                None => instance.state = TabState::Unavailable(unavailable(&id)),
                Some(false) => instance.state = TabState::Ready,
                Some(true) => {
                    self.requests += 1;
                    match ide.request_tab_info(&id, &instance.token) {
                        Ok(ticket) => instance.ticket = Some(ticket),
                        Err(why) => instance.state = TabState::Refused(why),
                    }
                }
            }
        }
    }

    /// Take the descriptions that arrived. True when a tab changed.
    pub fn poll(&mut self, ide: &mut Ide) -> bool {
        let mut changed = false;
        let types = self.types.clone();
        for (tab, instance) in &mut self.instances {
            let Some(ticket) = instance.ticket else {
                continue;
            };
            let id = &types[tab.kind.0 as usize];
            match ide.tab_info(id, ticket) {
                TabInfoData::Pending => {}
                TabInfoData::Ready(info) => {
                    instance.ticket = None;
                    instance.info = Some(info);
                    instance.state = TabState::Ready;
                    changed = true;
                }
                TabInfoData::Failed(why) => {
                    instance.ticket = None;
                    instance.state = TabState::Refused(why);
                    changed = true;
                }
            }
        }
        changed
    }

    /// The registry changed: tabs of a type that went away become
    /// placeholders; tabs of a type that came (back) are described again.
    pub fn registry_changed(&mut self, ide: &mut Ide) {
        for (tab, instance) in &mut self.instances {
            let id = &self.types[tab.kind.0 as usize];
            let registered = ide.presentation().tab_type(id).is_some();
            match (&instance.state, registered) {
                // A restored tab nobody looked at stays inert.
                (TabState::Unavailable(_), true) if !instance.shown => {
                    instance.state = TabState::Restored;
                }
                (TabState::Unavailable(_), true) => instance.state = TabState::Resolving,
                (_, false) => {
                    if let Some(ticket) = instance.ticket.take() {
                        ide.cancel_capability(ticket);
                    }
                    instance.state = TabState::Unavailable(unavailable(id));
                }
                _ => {}
            }
        }
        self.resolve(ide);
    }

    /// Describe `tab` again (the service said it changed).
    pub fn refresh(&mut self, ide: &mut Ide, tab: ContributedTab) {
        if let Some(instance) = self.instances.get_mut(&tab)
            && !matches!(instance.state, TabState::Unavailable(_))
        {
            if let Some(ticket) = instance.ticket.take() {
                ide.cancel_capability(ticket);
            }
            instance.state = TabState::Resolving;
        }
        self.resolve(ide);
    }

    /// The strip label of `tab`: the service's title when it gave one,
    /// else the type's title (or its id when the type is gone).
    pub fn label(&self, ide: &Ide, tab: ContributedTab) -> Option<TabLabel> {
        let instance = self.instances.get(&tab)?;
        let id = self.type_of(tab)?;
        let descriptor = ide.presentation().tab_type(id);
        let kind = descriptor.map_or_else(|| id.to_owned(), |d| d.title.clone());
        Some(match &instance.info {
            Some(info) if instance.state == TabState::Ready => TabLabel {
                title: info.title.clone(),
                icon: info
                    .icon
                    .clone()
                    .or_else(|| descriptor.and_then(|d| d.icon.clone())),
                dirty: info.dirty,
                kind,
            },
            _ => TabLabel {
                title: kind.clone(),
                icon: descriptor.and_then(|d| d.icon.clone()),
                dirty: false,
                kind,
            },
        })
    }

    /// The placeholder `tab` draws instead of its content, if any.
    pub fn placeholder(&self, ide: &Ide, tab: ContributedTab) -> Option<Placeholder> {
        let instance = self.instances.get(&tab)?;
        let title = self.label(ide, tab)?.title;
        let reason = match &instance.state {
            TabState::Ready => return None,
            TabState::Resolving | TabState::Restored => "Loading…".to_owned(),
            TabState::Unavailable(why) | TabState::Refused(why) => why.clone(),
        };
        Some(Placeholder { title, reason })
    }

    /// Why closing `tab` should be confirmed: only when its type asks for
    /// it and the service gave a reason.
    pub fn close_reason(&self, ide: &Ide, tab: ContributedTab) -> Option<String> {
        let instance = self.instances.get(&tab)?;
        let confirm = self
            .type_of(tab)
            .and_then(|id| ide.presentation().tab_type(id))
            .is_some_and(|d| d.confirm_close);
        confirm
            .then(|| instance.info.as_ref()?.close_reason.clone())
            .flatten()
    }

    /// Drop `tab` (its last view closed). Nothing is sent to the service:
    /// its work goes on. Returns the type id and token, for Reopen Closed
    /// Editor and restore.
    pub fn close(&mut self, ide: &mut Ide, tab: ContributedTab) -> Option<(String, String)> {
        let instance = self.instances.remove(&tab)?;
        if let Some(ticket) = instance.ticket {
            ide.cancel_capability(ticket);
        }
        Some((self.type_of(tab)?.to_owned(), instance.token))
    }

    /// What P4-010 stores to restore the open tabs whose type allows it:
    /// the type id and the token, nothing else.
    pub fn restore_records(&self, ide: &Ide) -> Vec<RestoreRecord> {
        self.instances
            .iter()
            .filter_map(|(tab, i)| {
                let id = self.type_of(*tab)?;
                ide.presentation()
                    .tab_type(id)
                    .is_some_and(|d| d.restore)
                    .then(|| RestoreRecord {
                        tab_type: id.to_owned(),
                        token: i.token.clone(),
                    })
            })
            .collect()
    }
}

/// One contributed tab as the layout store will keep it: the type id and
/// the token, nothing else (the shape agreed for P4-010, which writes and
/// reads it as `{"tabType", "token"}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRecord {
    pub tab_type: String,
    pub token: String,
}

fn unavailable(id: &str) -> String {
    format!("Nothing provides `{id}` now: the extension that adds it is off or not installed.")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use ide_core::access::{AccessClass, Sensitivity};
    use ide_core::ai::tools::{
        ExecutionPlan, ToolError, ToolInput, ToolLimits, ToolOutput, ToolStart, validate,
    };
    use ide_core::ai_tools::ToolSession;
    use ide_core::capabilities::{
        Capability, CapabilityHandler, CostHints, NativeCapability, budget,
    };
    use ide_core::contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
    use ide_core::presentation::{Presentation, TabInstances, TabTypeDescriptor, ViewContent};
    use ide_core::{Ide, IdeOptions};
    use serde_json::{Value, json};

    use super::*;
    use crate::model::layouts::Layouts;
    use crate::model::shell::{Closed, Shell, ShellRun, TabKey};

    fn describe(
        _: &mut ToolSession<'_>,
        _: u64,
        input: &ToolInput,
        _: &ToolLimits,
        _: Option<&ExecutionPlan>,
    ) -> Result<ToolStart, ToolError> {
        let args: Value = input.typed().unwrap_or(Value::Null);
        let instance = args["instance"].as_str().unwrap_or_default().to_owned();
        let content = if instance == "broken" {
            "not json".to_owned()
        } else {
            json!({
                "title": format!("Report {instance}"),
                "dirty": instance == "b",
                "closeReason": "it is still being written",
            })
            .to_string()
        };
        Ok(ToolStart::Done(ToolOutput {
            content,
            items: 1,
            ..ToolOutput::default()
        }))
    }

    fn query() -> Capability {
        Capability {
            descriptor: CapabilityDescriptor {
                id: "test.describe".into(),
                version: 1,
                contract: ContractId::parse("sorite.capability.query").unwrap(),
                description: "Describes a report tab.".into(),
                output: "a tab description.".into(),
                input_schema: json!({"type": "object", "properties": {"instance": {"type": "string"}}, "required": ["instance"], "additionalProperties": false}),
                class: AccessClass::Query(Sensitivity::Structure),
                cost: CostHints {
                    may_block: false,
                    expected_bytes: 256,
                },
                limits: budget(64 * 1024, 64 * 1024, 10, Duration::from_secs(5)),
                origin: Origin::BuiltIn,
                tool: false,
                context: None,
            },
            handler: CapabilityHandler::Native(NativeCapability::Query {
                owner: "tests",
                validate: validate::tab,
                start: describe,
            }),
        }
    }

    /// A synthetic, non-AI tab type.
    fn report() -> TabTypeDescriptor {
        TabTypeDescriptor {
            id: "test.report".into(),
            title: "Report".into(),
            icon: Some("list-tree".into()),
            content: ViewContent::BuiltIn,
            instances: TabInstances::Many { max: 2 },
            describe: Some("test.describe".into()),
            restore: true,
            confirm_close: true,
            origin: Origin::BuiltIn,
        }
    }

    struct Fixture {
        dir: PathBuf,
        ide: Ide,
        shell: Shell,
        tabs: ContributedTabs,
    }

    fn fixture(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("aw-tabs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ide_core::config::ConfigPaths::at(
            dir.join("config"),
        )));
        ide.register_capability(query()).unwrap();
        ide.register_presentation(Presentation::TabType(report()))
            .unwrap();
        let layouts = Layouts::load(&dir.join("workbench.toml"), Some(&dir));
        Fixture {
            dir,
            ide,
            shell: Shell::new(layouts),
            tabs: ContributedTabs::default(),
        }
    }

    fn settle(f: &mut Fixture) {
        let deadline = Instant::now() + Duration::from_secs(10);
        f.tabs.resolve(&mut f.ide);
        while f
            .tabs
            .open_tabs()
            .any(|t| f.tabs.state(t) == Some(&TabState::Resolving))
        {
            f.ide.poll(Instant::now());
            f.ide.wait_for_background(Duration::from_millis(2));
            f.tabs.poll(&mut f.ide);
            assert!(Instant::now() < deadline, "descriptions never came");
        }
    }

    fn all(_: &str) -> bool {
        true
    }

    fn none(_: &PathBuf) -> bool {
        false
    }

    #[test]
    fn a_contributed_tab_type_goes_through_every_generic_tab_operation() {
        let mut f = fixture("generic");
        let descriptor = report();
        let a = f.tabs.open("test.report", "a", Some(&descriptor)).unwrap();
        assert_eq!(
            f.tabs.open("test.report", "a", Some(&descriptor)).unwrap(),
            a,
            "the same instance is the same tab"
        );
        let b = f.tabs.open("test.report", "b", Some(&descriptor)).unwrap();
        assert_eq!(
            f.tabs.open("test.report", "c", Some(&descriptor)),
            Err(OpenError::TooMany(2))
        );
        assert_eq!(f.tabs.requests, 0, "nothing asked before it is shown");
        let (ka, kb) = (TabKey::Contributed(a), TabKey::Contributed(b));
        f.shell.open(ka);
        f.shell.open(kb);
        settle(&mut f);
        assert_eq!(f.tabs.requests, 2);
        let label = f.tabs.label(&f.ide, b).unwrap();
        assert_eq!(label.title, "Report b");
        assert!(label.dirty);
        assert_eq!(label.icon.as_deref(), Some("list-tree"));
        assert_eq!(label.kind, "Report");
        assert_eq!(f.tabs.placeholder(&f.ide, a), None);

        // Pin, reorder (drag within the group), split, move between
        // groups, cycle: the shell's own operations, nothing per type.
        f.shell.run("view.togglePinEditor", &all, &none);
        assert_eq!(f.shell.groups.groups[0].tabs, [kb, ka], "pinned first");
        f.shell.run("view.togglePinEditor", &all, &none);
        let before = f.shell.groups.groups[0].tabs.clone();
        f.shell.groups.reorder(0, &before[0], &before[1]);
        assert_eq!(f.shell.groups.groups[0].tabs, [before[1], before[0]]);
        assert_eq!(f.shell.run("view.splitEditor", &all, &none), ShellRun::Done);
        assert_eq!(f.shell.groups.groups.len(), 2);
        f.shell.groups.move_to_group(0, &ka, 1, None);
        assert!(f.shell.groups.groups[1].tabs.contains(&ka));
        f.shell.run(ide_core::commands::ids::NEXT_TAB, &all, &none);
        assert!(
            f.shell
                .active_tab()
                .is_some_and(|t| t.contributed().is_some())
        );

        // Maximise: the window's distraction-free layout hides the docks
        // and leaves the contributed tab where it was.
        let active = f.shell.active_tab();
        f.shell.run("view.distractionFree", &all, &none);
        assert_eq!(f.shell.active_tab(), active);
        f.shell.run("view.distractionFree", &all, &none);

        // Closing asks only with the service's reason; the close itself
        // drops the instance and remembers it for Reopen Closed Editor.
        assert_eq!(
            f.tabs.close_reason(&f.ide, a).as_deref(),
            Some("it is still being written")
        );
        assert!(f.shell.close_contributed(1, b, None), "still on the left");
        let groups: Vec<usize> = (0..f.shell.groups.groups.len())
            .filter(|g| f.shell.groups.groups[*g].tabs.contains(&ka))
            .collect();
        for g in groups {
            let still = f
                .shell
                .groups
                .groups
                .iter()
                .filter(|x| x.tabs.contains(&ka))
                .count()
                > 1;
            let record = if still {
                None
            } else {
                f.tabs.close(&mut f.ide, a)
            };
            f.shell.close_contributed(g, a, record);
        }
        assert!(!f.shell.groups.is_open(&ka));
        assert!(f.tabs.state(a).is_none());
        assert_eq!(
            f.shell.closed.last(),
            Some(&Closed::Tab {
                tab_type: "test.report".into(),
                token: "a".into()
            })
        );
        assert_eq!(
            f.shell.run("view.reopenClosedEditor", &all, &none),
            ShellRun::ReopenTab {
                tab_type: "test.report".into(),
                token: "a".into()
            }
        );
        let again = f.tabs.open("test.report", "a", Some(&descriptor)).unwrap();
        assert_ne!(again, a, "a new instance key");
        assert_eq!(
            f.tabs.restore_records(&f.ide),
            [
                RestoreRecord {
                    tab_type: "test.report".into(),
                    token: "b".into()
                },
                RestoreRecord {
                    tab_type: "test.report".into(),
                    token: "a".into()
                }
            ]
        );
        let _ = std::fs::remove_dir_all(&f.dir);
    }

    #[test]
    fn unresolved_refused_and_disabled_tabs_draw_placeholders_with_reasons() {
        let mut f = fixture("placeholders");
        let descriptor = report();
        // A restored tab whose type nothing registers.
        let gone = f.tabs.open("acme.reports/report", "x", None).unwrap();
        let place = f.tabs.placeholder(&f.ide, gone).unwrap();
        assert_eq!(place.title, "acme.reports/report");
        assert!(place.reason.contains("off or not installed"), "{place:?}");
        // A description that fails.
        let broken = f
            .tabs
            .open("test.report", "broken", Some(&descriptor))
            .unwrap();
        assert_eq!(
            f.tabs.placeholder(&f.ide, broken).unwrap().reason,
            "Loading…"
        );
        settle(&mut f);
        assert!(matches!(f.tabs.state(broken), Some(TabState::Refused(_))));
        let place = f.tabs.placeholder(&f.ide, broken).unwrap();
        assert_eq!(place.title, "Report", "the type's title stands in");
        assert!(place.reason.contains("not an object"), "{place:?}");
        // Its type unregistered: every open tab of it becomes a
        // placeholder; registered again, they are described again.
        let ok = f.tabs.open("test.report", "ok", Some(&descriptor)).unwrap();
        settle(&mut f);
        assert_eq!(f.tabs.state(ok), Some(&TabState::Ready));
        // The type the restored tab names arrives (its extension came on),
        // then goes again.
        f.ide
            .register_presentation(Presentation::TabType(TabTypeDescriptor {
                id: "acme.reports/report".into(),
                origin: Origin::Extension {
                    id: ExtensionId::parse("acme.reports").unwrap(),
                },
                describe: None,
                content: ViewContent::Declarative {
                    model: ide_core::presentation::ViewModelKind::Tree,
                    source: "test.describe".into(),
                },
                ..report()
            }))
            .unwrap();
        f.tabs.registry_changed(&mut f.ide);
        assert_eq!(f.tabs.state(gone), Some(&TabState::Ready));
        assert_eq!(f.tabs.label(&f.ide, gone).unwrap().title, "Report");
        f.ide
            .unregister_presentation(
                "acme.reports/report",
                &Origin::Extension {
                    id: ExtensionId::parse("acme.reports").unwrap(),
                },
            )
            .unwrap();
        f.tabs.registry_changed(&mut f.ide);
        assert!(matches!(f.tabs.state(gone), Some(TabState::Unavailable(_))));
        assert_eq!(f.tabs.state(ok), Some(&TabState::Ready), "others stay");
        assert_eq!(
            f.tabs.open("test.report", "a\nb", Some(&descriptor)),
            Err(OpenError::BadToken)
        );
        let _ = std::fs::remove_dir_all(&f.dir);
    }
}
