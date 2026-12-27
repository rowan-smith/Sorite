//! Connections to services and what each may be used for (DS-004, ADR
//! 0068): kept for the person and never in a workspace, used for exactly
//! what was allowed and where, and stopped the moment that ends.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{ActionNeeds, ContractError, NodeId, ServiceClass, ServiceConnectionId};
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::services::synthetic::{Control, KIND};
use ide_core::services::{
    AccessAsk, AccessRequest, ConnectionDraft, ConnectionState, ConnectionView, Invoked,
    OperationState, REMOTE_REFUSED,
};
use ide_core::testing::TestTarget;
use ide_core::{Ide, IdeOptions};

const HERE: &str = "the memory of Sorite";

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    ide: Ide,
    control: Arc<Control>,
}

fn session(base: &Path) -> (Ide, Arc<Control>) {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut ide = Ide::new(options);
    let control = ide.register_synthetic_service();
    (ide, control)
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (mut ide, control) = session(&base);
    ide.services_shown(true);
    Fixture {
        _dir: dir,
        base,
        ide,
        control,
    }
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn draft(kind: &str, settings: &[(&str, &str)]) -> ConnectionDraft {
    ConnectionDraft {
        service: KIND.into(),
        connection_kind: kind.into(),
        name: "Farm".into(),
        settings: settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        secrets: BTreeMap::new(),
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(
            Instant::now() < deadline,
            "never: {what}; {:?}",
            ide.service_connections()
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn view(ide: &Ide, c: ServiceConnectionId) -> ConnectionView {
    ide.service_connections()
        .into_iter()
        .find(|v| v.id == c)
        .unwrap()
}

/// Ask for access as the window does, and return what the person reads.
fn ask(ide: &mut Ide, c: ServiceConnectionId) -> AccessRequest {
    ide.service_ask_access(c);
    wait(ide, "the request", |ide| {
        matches!(ide.service_access_request(), Some(AccessAsk::Ready(_)))
    });
    match ide.service_access_request() {
        Some(AccessAsk::Ready(r)) => (**r).clone(),
        other => panic!("{other:?}"),
    }
}

fn allow(ide: &mut Ide, c: ServiceConnectionId, classes: &[ServiceClass]) {
    let request = ask(ide, c);
    ide.service_allow(request.id, &classes.iter().copied().collect())
        .unwrap();
}

fn connected(ide: &mut Ide, c: ServiceConnectionId) {
    wait(ide, "connected", |ide| {
        matches!(view(ide, c).state, ConnectionState::Connected(_))
    });
}

fn read(ide: &mut Ide, c: ServiceConnectionId) {
    connected(ide, c);
    for parent in [None, Some(id("workers"))] {
        wait(ide, "a list", |ide| {
            ide.service_expand(c, parent.as_ref());
            ide.service_children(c, parent.as_ref())
                .is_some_and(|l| !l.loading && !l.nodes.is_empty())
        });
    }
}

impl Fixture {
    fn add(&mut self) -> ServiceConnectionId {
        self.ide
            .add_service_connection(KIND, "local", "Farm", BTreeMap::new())
            .unwrap()
    }

    fn allowed(&mut self, classes: &[ServiceClass]) -> ServiceConnectionId {
        let c = self.add();
        allow(&mut self.ide, c, classes);
        read(&mut self.ide, c);
        c
    }

    fn quiet(&mut self) {
        wait(&mut self.ide, "everything to stop", |ide| {
            let n = ide.service_counts();
            (n.running, n.waiting, n.watches, n.streams, n.samplers) == (0, 0, 0, 0, 0)
        });
    }

    fn quiet_but_watched(&mut self) {
        wait(&mut self.ide, "every call to end", |ide| {
            let n = ide.service_counts();
            (n.running, n.waiting) == (0, 0)
        });
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.base.join("config/service-connections.toml")).unwrap()
    }
}

#[test]
fn nothing_is_reached_before_the_person_allows_it() {
    let mut f = fixture();
    let c = f.add();
    f.ide.service_connect(c);
    f.ide.service_expand(c, None);
    f.ide.poll(Instant::now());
    assert_eq!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess("Sorite was not allowed to use it yet.".into())
    );
    assert_eq!(f.ide.service_counts().calls, 0);
    assert!(f.control.reached.lock().unwrap().is_empty());

    // Asking finds out where it leads, without contacting it.
    let request = ask(&mut f.ide, c);
    assert_eq!(request.endpoint.as_deref(), Some(HERE));
    assert_eq!(request.connection_name, "Farm");
    assert_eq!(request.offered, ServiceClass::ALL);
    assert!(request.note.unwrap().contains("can read the files"));
    assert!(f.control.reached.lock().unwrap().is_empty());
    f.ide.service_access_decline();
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.service_counts().watches, 0);
    assert!(matches!(
        f.ide.service_allow(request.id, &BTreeSet::new()),
        Err(why) if why.contains("Look at it again")
    ));

    // Allowed to look, and only that.
    allow(&mut f.ide, c, &[]);
    read(&mut f.ide, c);
    assert_eq!(
        f.control.reached.lock().unwrap()[0],
        (HERE.to_owned(), None),
        "it is told exactly where to go"
    );
    let access = view(&f.ide, c).access.unwrap();
    assert_eq!(access.classes, BTreeSet::from([ServiceClass::Inspect]));
}

/// Every action a service declares, against every permission that lacks
/// one of its classes: none is carried out.
#[test]
fn no_action_runs_without_every_class_it_needs() {
    let mut f = fixture();
    let c = f.allowed(&[]);
    let actions = view(&f.ide, c).kind.actions.clone();
    assert!(actions.len() >= 4);
    let mut refusals = 0;
    for held in 0..16u8 {
        let held: Vec<ServiceClass> = ServiceClass::ALL
            .into_iter()
            .enumerate()
            .filter(|(i, _)| held & (1 << i) != 0)
            .map(|(_, class)| class)
            .collect();
        allow(&mut f.ide, c, &held);
        read(&mut f.ide, c);
        for action in &actions {
            for extra in std::iter::once(None).chain(action.may_need.iter().copied().map(Some)) {
                let lacks = action
                    .classes
                    .iter()
                    .copied()
                    .chain(extra)
                    .any(|k| k != ServiceClass::Inspect && !held.contains(&k));
                if !lacks {
                    continue;
                }
                *f.control.needs.lock().unwrap() = ActionNeeds {
                    classes: extra.into_iter().collect(),
                    ..ActionNeeds::default()
                };
                match f.ide.service_invoke(c, &action.id, &[id("workers/0")]) {
                    Err(ContractError::Denied { .. }) => {}
                    Ok(Invoked::Preparing) => {
                        let before = f.ide.service_operations(c).len();
                        wait(&mut f.ide, "the refusal", |ide| {
                            ide.service_operations(c).len() > before
                        });
                        let last = f.ide.service_operations(c).pop().unwrap();
                        assert!(
                            matches!(&last.state, OperationState::Failed(w) if w.contains("may not be used to")),
                            "{last:?}"
                        );
                    }
                    other => panic!("{} with {held:?}: {other:?}", action.id),
                }
                assert!(f.ide.service_confirmation().is_none());
                refusals += 1;
            }
        }
    }
    assert!(refusals > 30, "{refusals}");
    assert!(f.control.invocations.lock().unwrap().is_empty());
}

#[test]
fn an_action_that_does_more_than_usual_is_asked_about_with_what_it_does() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    let clean = |f: &mut Fixture| {
        assert_eq!(
            f.ide.service_invoke(c, "clean", &[id("workers/0")]),
            Ok(Invoked::Preparing)
        );
    };
    // As usual: it starts.
    clean(&mut f);
    wait(&mut f.ide, "it to end", |ide| {
        ide.service_operations(c)
            .last()
            .is_some_and(|o| !o.state.is_live())
    });
    assert_eq!(f.control.invocations.lock().unwrap().len(), 1);

    *f.control.needs.lock().unwrap() = ActionNeeds {
        classes: vec![ServiceClass::Execute],
        elevated: Some("It can change\nfiles of this computer".into()),
        ..ActionNeeds::default()
    };
    clean(&mut f);
    wait(&mut f.ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let q = f.ide.service_confirmation().cloned().unwrap();
    assert_eq!(q.classes, [ServiceClass::Operate, ServiceClass::Execute]);
    assert_eq!(
        q.elevated.as_deref(),
        Some("It can changefiles of this computer")
    );
    assert_eq!(q.endpoint.as_deref(), Some(HERE));

    // It would do something else by the time the person agrees.
    f.control
        .needs
        .lock()
        .unwrap()
        .classes
        .push(ServiceClass::Destroy);
    let op = f.ide.service_confirm(q.id).unwrap();
    wait(&mut f.ide, "it to be refused", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    assert!(matches!(
        f.ide.service_operation(op).unwrap().state,
        OperationState::Failed(_)
    ));
    assert_eq!(f.control.invocations.lock().unwrap().len(), 1, "not again");

    // More than the extension declares.
    let mut kind = ide_core::services::synthetic::descriptor();
    kind.actions
        .iter_mut()
        .find(|a| a.id == "clean")
        .unwrap()
        .may_need = vec![ServiceClass::Execute];
    f.ide.register_service_kind(kind).unwrap();
    let before = f.ide.service_operations(c).len();
    clean(&mut f);
    wait(&mut f.ide, "the refusal", |ide| {
        ide.service_operations(c).len() > before
    });
    let last = f.ide.service_operations(c).pop().unwrap();
    assert!(last.state.text().contains("does not declare"), "{last:?}");
}

#[test]
fn a_connection_that_leads_elsewhere_is_asked_about_again() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    f.control.invocations.lock().unwrap().clear();
    // Between looking and acting, something outside Sorite moved it.
    *f.control.endpoint.lock().unwrap() = Some("other.example".into());
    let Ok(Invoked::Started(op)) = f.ide.service_invoke(c, "stop", &[id("workers/0")]) else {
        panic!("not started");
    };
    let elsewhere = format!("It leads to other.example now. You allowed {HERE}.");
    wait(&mut f.ide, "the permission to end", |ide| {
        view(ide, c).state == ConnectionState::NeedsAccess(elsewhere.clone())
    });
    assert!(view(&f.ide, c).access.is_none());
    assert!(f.control.invocations.lock().unwrap().is_empty());
    let state = f.ide.service_operation(op).unwrap().state;
    assert!(state.text().contains("somewhere else"), "{state:?}");
    assert!(f.ide.service_children(c, None).is_none(), "nothing is kept");
    f.quiet();
    assert!(!f.file().contains("[connections.access]"), "nor on disk");

    // The next question says why. Then it goes there, and only there.
    let request = ask(&mut f.ide, c);
    assert_eq!(request.withdrawn.as_deref(), Some(elsewhere.as_str()));
    assert_eq!(request.endpoint.as_deref(), Some("other.example"));
    f.ide.service_allow(request.id, &BTreeSet::new()).unwrap();
    connected(&mut f.ide, c);
    assert_eq!(
        f.control.reached.lock().unwrap().last().unwrap().0,
        "other.example"
    );

    // Moved while not in use: found out before it is contacted.
    f.ide.service_disconnect(c);
    let reached = f.control.reached.lock().unwrap().len();
    *f.control.endpoint.lock().unwrap() = Some("third.example".into());
    f.ide.service_connect(c);
    wait(&mut f.ide, "the permission to end", |ide| {
        matches!(view(ide, c).state, ConnectionState::NeedsAccess(_))
    });
    assert_eq!(f.control.reached.lock().unwrap().len(), reached);
}

#[test]
fn a_question_is_about_the_place_it_named() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    let Ok(Invoked::Confirm(q)) = f.ide.service_invoke(c, "remove", &[id("workers/0")]) else {
        panic!("not asked");
    };
    *f.control.endpoint.lock().unwrap() = Some("other.example".into());
    f.ide.service_confirm(q.id).unwrap();
    wait(&mut f.ide, "the permission to end", |ide| {
        matches!(view(ide, c).state, ConnectionState::NeedsAccess(_))
    });
    assert!(f.control.invocations.lock().unwrap().is_empty());
    assert!(f.control.removed.lock().unwrap().is_empty());
}

#[test]
fn a_provider_that_cannot_say_where_it_leads_is_only_read() {
    let mut f = fixture();
    f.control.nowhere.store(true, Ordering::SeqCst);
    let c = f.add();
    let request = ask(&mut f.ide, c);
    assert_eq!(request.endpoint, None);
    assert_eq!(request.offered, [ServiceClass::Inspect]);
    assert!(
        f.ide
            .service_allow(request.id, &BTreeSet::from([ServiceClass::Operate]))
            .is_err()
    );
    allow(&mut f.ide, c, &[]);
    read(&mut f.ide, c);

    // What it says has to be clear.
    for bad in ["", "a\nb", "a\u{202e}b", &"x".repeat(2000)] {
        f.control.nowhere.store(false, Ordering::SeqCst);
        *f.control.endpoint.lock().unwrap() = Some(bad.to_owned());
        f.ide.service_ask_access(c);
        wait(&mut f.ide, "the failure", |ide| {
            matches!(
                ide.service_access_request(),
                Some(AccessAsk::Failed { reason, .. }) if reason.contains("did not say clearly")
            )
        });
    }
}

#[test]
fn taking_it_back_ends_everything_in_the_same_turn() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    let s = f
        .ide
        .service_open_stream(c, &id("workers/0"), "log")
        .unwrap();
    f.ide.service_streams_shown(&BTreeSet::from([s]));
    f.ide.service_measure(c, &[id("workers/0")]);
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the stream and sampler", |_| {
        control.open_streams() == 1 && control.samplers() == 1
    });
    f.ide.service_open_detail(c, &id("workers/0"));
    let channel = f.ide.service_stream(s).unwrap().channel.clone();
    f.control.hold();
    let Ok(Invoked::Started(op)) = f.ide.service_invoke(c, "stop", &[id("workers/1")]) else {
        panic!("not started");
    };
    wait(&mut f.ide, "it to run", |ide| {
        ide.service_operation(op).unwrap().state == OperationState::Running
    });
    let Ok(Invoked::Confirm(q)) = f.ide.service_invoke(c, "remove", &[id("workers/0")]) else {
        panic!("not asked");
    };

    f.ide.service_withdraw_access(c);
    // At once, without a turn of the session.
    assert_eq!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess("You took the permission back.".into())
    );
    assert!(f.ide.service_children(c, None).is_none());
    assert!(f.ide.service_detail(c, &id("workers/0")).is_none());
    assert!(f.ide.output_since(&channel, 0, 1).is_none());
    assert!(f.ide.service_confirmation().is_none());
    assert_eq!(f.ide.service_confirm(q.id), Err(ContractError::Stale));
    assert_eq!(
        f.ide.service_operation(op).unwrap().state,
        OperationState::Cancelling
    );
    f.quiet();
    assert_eq!((control.open_streams(), control.samplers()), (0, 0));
    f.control.release();
    f.ide.service_expand(c, None);
    f.ide.service_connect(c);
    let calls = f.ide.service_counts().calls;
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.service_counts().calls, calls);
    assert!(
        f.ide
            .service_open_stream(c, &id("workers/0"), "log")
            .is_err()
    );
}

#[test]
fn a_narrower_permission_stops_what_it_no_longer_covers() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    f.control.hold();
    let Ok(Invoked::Started(op)) = f.ide.service_invoke(c, "stop", &[id("workers/1")]) else {
        panic!("not started");
    };
    let request = ask(&mut f.ide, c);
    assert_eq!(request.held.len(), 4);
    f.ide.service_allow(request.id, &BTreeSet::new()).unwrap();
    assert!(!matches!(
        f.ide.service_operation(op).unwrap().state,
        OperationState::Running | OperationState::Waiting
    ));
    f.control.release();
    assert!(matches!(
        f.ide.service_invoke(c, "stop", &[id("workers/1")]),
        Err(ContractError::Denied { .. })
    ));
}

#[test]
fn connections_and_permissions_are_kept_for_the_person() {
    let mut f = fixture();
    let c = f.allowed(&[ServiceClass::Operate]);
    let second = f
        .ide
        .save_service_connection(None, &draft("address", &[("address", "farm.example:7000")]))
        .unwrap();
    f.ide.remove_service_connection(second);
    let (mut again, _control) = session(&f.base);
    again.services_shown(true);
    read(&mut again, c);
    let v = view(&again, c);
    assert_eq!(v.name, "Farm");
    assert_eq!(
        v.access.unwrap().classes,
        BTreeSet::from([ServiceClass::Inspect, ServiceClass::Operate])
    );
    // A number is never used again: it names permissions and secrets.
    let third = again
        .add_service_connection(KIND, "local", "Third", BTreeMap::new())
        .unwrap();
    assert!(third.0 > second.0);

    // The first window follows before it acts.
    again.service_withdraw_access(c);
    assert!(matches!(
        f.ide.service_invoke(c, "stop", &[id("workers/0")]),
        Err(ContractError::Unavailable { .. })
    ));
    assert!(f.ide.service_connections().iter().any(|v| v.id == third));
    assert!(f.control.invocations.lock().unwrap().is_empty());
}

/// The file cannot be written: the permission ends all the same, and stays
/// ended when another window changes the file.
#[cfg(unix)]
#[test]
fn a_permission_that_ended_does_not_come_back_from_the_file() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    let path = f.base.join("config/service-connections.toml");
    let text = f.file();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    f.ide.service_withdraw_access(c);
    assert!(f.ide.service_connections_problem().is_some());
    // Nor is it removed only in this window.
    f.ide.remove_service_connection(c);
    assert_eq!(f.ide.service_connections().len(), 1);
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, text + "\n# another window was here\n").unwrap();
    assert!(f.file().contains("[connections.access]"));
    f.ide.services_shown(false);
    f.ide.services_shown(true);
    f.ide.poll(Instant::now());
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(_)
    ));
    assert!(!f.file().contains("[connections.access]"), "saved now");
    assert_eq!(f.ide.service_connections_problem(), None);
}

#[test]
fn another_installation_of_the_extension_does_not_inherit_the_permission() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    f.ide.services_shown(false);
    let path = f.base.join("config/service-connections.toml");
    let text = f.file();
    assert!(text.contains("install = \"sorite\""), "{text}");
    std::fs::write(
        &path,
        text.replace("install = \"sorite\"", "install = \"was-another\""),
    )
    .unwrap();
    let (mut again, control) = session(&f.base);
    again.services_shown(true);
    wait(
        &mut again,
        "the question",
        |ide| matches!(&view(ide, c).state, ConnectionState::NeedsAccess(why) if why.contains("installed again")),
    );
    assert!(control.reached.lock().unwrap().is_empty());
}

#[test]
fn a_file_that_cannot_be_read_is_never_overwritten() {
    for (text, says) in [
        ("version = 99\n", "a newer Sorite wrote it"),
        ("version = \"one\"\nconnections = 3", "cannot be used"),
    ] {
        let f = fixture();
        let path = f.base.join("config/service-connections.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let (mut ide, _control) = session(&f.base);
        assert!(
            ide.service_connections_problem().unwrap().contains(says),
            "{:?}",
            ide.service_connections_problem()
        );
        let refused = ide.add_service_connection(KIND, "local", "Farm", BTreeMap::new());
        assert!(refused.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn values_are_checked_and_other_computers_wait() {
    let mut f = fixture();
    let refuse = |f: &mut Fixture, d: &ConnectionDraft, says: &str| {
        let why = f.ide.save_service_connection(None, d).unwrap_err();
        assert!(why.contains(says), "{why}");
    };
    refuse(&mut f, &draft("elsewhere", &[]), REMOTE_REFUSED);
    refuse(&mut f, &draft("nothing", &[]), "has no `nothing`");
    refuse(
        &mut f,
        &draft("address", &[("path", "x")]),
        "no field `path`",
    );
    refuse(
        &mut f,
        &draft("address", &[("address", "a\nb")]),
        "one line",
    );
    refuse(
        &mut f,
        &draft("address", &[("address", "a\u{202e}b")]),
        "one line",
    );
    refuse(
        &mut f,
        &draft("address", &[("address", &"x".repeat(5000))]),
        "one line",
    );
    refuse(
        &mut f,
        &draft("address", &[("transport", "magic")]),
        "not one of its choices",
    );
    refuse(
        &mut f,
        &draft("address", &[("token", "in the open")]),
        "credential store",
    );
    let mut d = draft("address", &[]);
    d.secrets.insert("address".into(), Some("x".into()));
    refuse(&mut f, &d, "not a secret");
    d = draft("address", &[]);
    d.name = " \n ".into();
    refuse(&mut f, &d, "name");
    assert!(f.ide.service_connections().is_empty());

    // Unfinished: kept, and it says what is missing.
    let c = f
        .ide
        .save_service_connection(None, &draft("address", &[("address", " ")]))
        .unwrap();
    assert_eq!(
        view(&f.ide, c).state,
        ConnectionState::Unavailable("Address is missing".into())
    );
    f.ide.service_ask_access(c);
    assert!(matches!(
        f.ide.service_access_request(),
        Some(AccessAsk::Failed { reason, .. }) if reason == "Address is missing"
    ));
}

#[test]
fn secrets_go_to_one_call_and_nowhere_else() {
    let mut f = fixture();
    let mut d = draft("address", &[("address", "farm.example:7000")]);
    d.secrets.insert("token".into(), Some("sesame-9431".into()));
    assert!(!format!("{d:?}").contains("sesame"));
    let c = f.ide.save_service_connection(None, &d).unwrap();
    let request = ask(&mut f.ide, c);
    assert_eq!(request.endpoint.as_deref(), Some("farm.example:7000"));
    f.ide.service_allow(request.id, &BTreeSet::new()).unwrap();
    connected(&mut f.ide, c);
    assert_eq!(
        f.control.reached.lock().unwrap()[0],
        ("farm.example:7000".into(), Some("sesame-9431".into()))
    );
    // The provider kept the handle: it is dead.
    let kept = f.control.kept_secrets.lock().unwrap().take().unwrap();
    assert_eq!(kept.get("token"), None);
    assert!(!format!("{:?}", view(&f.ide, c)).contains("sesame"));
    assert!(!f.file().contains("sesame"));
    assert!(f.file().contains("token"), "its name is");

    // Forgotten with the connection.
    let account = format!("services/{}.token", c.0);
    f.ide.remove_service_connection(c);
    let index = f.base.join("config/credentials.toml");
    wait(&mut f.ide, "the secret to go", |_| {
        !std::fs::read_to_string(&index)
            .unwrap_or_default()
            .contains(&account)
    });
}

#[test]
fn changing_how_it_is_reached_asks_again_unless_it_leads_to_the_same_place() {
    let mut f = fixture();
    let mut d = draft("address", &[("address", "farm.example:7000")]);
    let c = f.ide.save_service_connection(None, &d).unwrap();
    allow(&mut f.ide, c, &[ServiceClass::Operate]);
    connected(&mut f.ide, c);
    // Another name: nothing is let go.
    let epoch = view(&f.ide, c).epoch;
    d.name = "Orchard".into();
    f.ide.save_service_connection(Some(c), &d).unwrap();
    assert_eq!(view(&f.ide, c).epoch, epoch);
    assert_eq!(view(&f.ide, c).name, "Orchard");
    // Other settings, the same place.
    d.settings.insert("transport".into(), "sealed".into());
    f.ide.save_service_connection(Some(c), &d).unwrap();
    connected(&mut f.ide, c);
    assert!(view(&f.ide, c).access.is_some());
    // Another place.
    d.settings
        .insert("address".into(), "orchard.example".into());
    f.ide.save_service_connection(Some(c), &d).unwrap();
    wait(
        &mut f.ide,
        "the question",
        |ide| matches!(&view(ide, c).state, ConnectionState::NeedsAccess(why) if why.contains("orchard.example")),
    );
    // An answer to a question about the settings before.
    let request = ask(&mut f.ide, c);
    d.settings.insert("address".into(), "third.example".into());
    f.ide.save_service_connection(Some(c), &d).unwrap();
    assert!(f.ide.service_allow(request.id, &BTreeSet::new()).is_err());
    assert!(view(&f.ide, c).access.is_none());
}

#[test]
fn a_failed_connection_is_tried_again_more_and_more_slowly() {
    let mut f = fixture();
    f.control.unreachable.store(true, Ordering::SeqCst);
    let c = f.add();
    allow(&mut f.ide, c, &[]);
    let reached = |f: &Fixture| f.control.reached.lock().unwrap().len();
    let mut now;
    for (n, wait_s) in [(1, 2), (2, 4), (3, 8), (4, 16), (5, 32), (6, 60), (7, 60)] {
        wait(&mut f.ide, "the failure", |ide| {
            matches!(view(ide, c).state, ConnectionState::Unavailable(_))
        });
        assert_eq!(reached(&f), n);
        // The session wakes for it and not before.
        now = Instant::now();
        f.ide
            .poll(now + Duration::from_secs(wait_s) - Duration::from_millis(900));
        assert_eq!(reached(&f), n, "too early after {n}");
        now += Duration::from_secs(wait_s) + Duration::from_secs(1);
        f.ide.poll(now);
        let control = Arc::clone(&f.control);
        wait(&mut f.ide, "the next try", |_| {
            control.reached.lock().unwrap().len() > n
        });
    }
    // Hidden: no more tries.
    f.ide.services_shown(false);
    let n = reached(&f);
    now = Instant::now();
    f.ide.poll(now + Duration::from_secs(600));
    f.quiet();
    assert_eq!(reached(&f), n);
}

#[test]
fn a_person_can_disconnect_and_connect() {
    let mut f = fixture();
    let c = f.allowed(&[]);
    f.ide.service_disconnect(c);
    assert_eq!(view(&f.ide, c).state, ConnectionState::Disconnected);
    f.quiet();
    f.ide.services_shown(false);
    f.ide.services_shown(true);
    f.ide.service_expand(c, None);
    f.ide.poll(Instant::now());
    assert_eq!(view(&f.ide, c).state, ConnectionState::Disconnected);
    f.ide.service_connect(c);
    read(&mut f.ide, c);
    assert!(view(&f.ide, c).access.is_some(), "still allowed");
}

#[test]
fn a_connection_follows_the_computer_it_is_reached_from() {
    let mut f = fixture();
    let root = f.base.join("app");
    std::fs::create_dir_all(&root).unwrap();
    f.ide.open_workspace(&root).unwrap();
    let first = f.ide.roots()[0].id();
    let target = TestTarget::attach(&mut f.ide, first, "builder");
    let c = f.add();
    f.ide
        .service_set_target_for_test(c, target.target().clone());
    allow(&mut f.ide, c, &ServiceClass::ALL);
    read(&mut f.ide, c);
    f.control.hold();
    let Ok(Invoked::Started(op)) = f.ide.service_invoke(c, "stop", &[id("workers/1")]) else {
        panic!("not started");
    };
    target.disconnect(&mut f.ide);
    f.ide.poll(Instant::now());
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::Unavailable(why) if why.contains("not connected")
    ));
    assert!(f.ide.service_children(c, None).is_none());
    assert_ne!(
        f.ide.service_operation(op).unwrap().state,
        OperationState::Running
    );
    f.control.release();
    target.reconnect(&mut f.ide);
    read(&mut f.ide, c);

    // Reached from here instead: another permission.
    f.ide
        .service_set_target_for_test(c, ide_core::targets::ExecutionTarget::Local);
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(why) if why.contains("another computer")
    ));
}

#[test]
fn a_workspace_can_only_suggest() {
    let mut f = fixture();
    f.ide.services_shown(false);
    let root = f.base.join("app");
    std::fs::create_dir_all(root.join(".sorite")).unwrap();
    let suggest = |name: &str, kind: &str, more: &str| {
        format!("[[suggest]]\nname = {name:?}\nservice = {KIND:?}\nkind = {kind:?}\n{more}\n")
    };
    let mut text = suggest(
        "Team farm",
        "address",
        "settings = { address = \"farm.example\" }",
    );
    text += &suggest("Bad", "address", "settings = { token = \"x\" }");
    text += &suggest("Far", "elsewhere", "");
    for i in 0..30 {
        text += &suggest(&format!("More {i}"), "local", "");
    }
    std::fs::write(root.join(".sorite/services.toml"), &text).unwrap();
    f.ide.open_workspace(&root).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    f.ide.services_shown(true);
    f.ide.poll(Instant::now());
    let found = f.ide.service_suggestions().to_vec();
    assert_eq!(found.len(), 16);
    assert_eq!(found[0].name, "Team farm");
    assert_eq!(found[0].problem, None);
    assert!(found[1].problem.as_ref().unwrap().contains("credential"));
    assert!(found[1].settings.is_empty(), "what is wrong is not kept");
    assert_eq!(found[2].problem.as_deref(), Some(REMOTE_REFUSED));
    assert!(f.ide.service_connections().is_empty(), "never applied");
    assert_eq!(f.ide.service_counts().calls, 0);

    // Added by the person: no longer suggested, and still not allowed.
    let c = f
        .ide
        .save_service_connection(None, &draft("address", &[("address", "farm.example")]))
        .unwrap();
    f.ide.services_shown(false);
    f.ide.services_shown(true);
    assert!(
        f.ide
            .service_suggestions()
            .iter()
            .all(|s| s.name != "Team farm")
    );
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(_)
    ));
}

fn ended(ide: &mut Ide, op: u64) -> OperationState {
    wait(ide, "the end", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    ide.service_operation(op).unwrap().state
}

#[test]
fn another_service_at_the_same_address_is_asked_about_again() {
    let mut f = fixture();
    *f.control.identity.lock().unwrap() = Some("farm-one".into());
    let c = f.allowed(&ServiceClass::ALL);
    assert!(f.file().contains("farm-one"), "{}", f.file());

    // Allowing more for the same one does not ask which it is anew.
    allow(&mut f.ide, c, &ServiceClass::ALL);
    read(&mut f.ide, c);

    // Another one took its place between looking and acting.
    let Ok(Invoked::Confirm(q)) = f.ide.service_invoke(c, "remove", &[id("workers/0")]) else {
        panic!("not asked");
    };
    *f.control.identity.lock().unwrap() = Some("farm-two".into());
    let op = f.ide.service_confirm(q.id).unwrap();
    let state = ended(&mut f.ide, op);
    assert!(
        state.text().contains("another service answers"),
        "{state:?}"
    );
    let exchanged = format!("Another service answers at {HERE} now than the one you allowed.");
    assert_eq!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(exchanged.clone())
    );
    assert!(f.control.invocations.lock().unwrap().is_empty());
    let request = ask(&mut f.ide, c);
    assert_eq!(request.withdrawn.as_deref(), Some(exchanged.as_str()));
    f.ide
        .service_allow(request.id, &BTreeSet::from(ServiceClass::ALL))
        .unwrap();
    read(&mut f.ide, c);

    // While it was not in use, and one that does not say which it is.
    f.ide.service_disconnect(c);
    *f.control.identity.lock().unwrap() = None;
    f.ide.service_connect(c);
    wait(&mut f.ide, "the permission to end", |ide| {
        matches!(view(ide, c).state, ConnectionState::NeedsAccess(_))
    });
    assert!(f.ide.service_children(c, None).is_none());
}

#[test]
fn what_is_done_is_the_plan_the_person_agreed_to() {
    let mut f = fixture();
    let c = f.allowed(&ServiceClass::ALL);
    let plan = |f: &Fixture, plan: &str| {
        *f.control.needs.lock().unwrap() = ActionNeeds {
            classes: vec![ServiceClass::Destroy],
            elevated: None,
            changes: vec!["Worker mailer: replaced".into(), "a\u{202e}b\n".into()],
            plan: Some(plan.into()),
        };
    };
    let question = |f: &mut Fixture| {
        assert_eq!(
            f.ide.service_invoke(c, "clean", &[id("workers/0")]),
            Ok(Invoked::Preparing)
        );
        wait(&mut f.ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        f.ide.service_confirmation().cloned().unwrap()
    };
    plan(&f, "one");
    let q = question(&mut f);
    assert_eq!(q.changes, ["Worker mailer: replaced", "ab"]);
    // The same lines, and still another plan.
    plan(&f, "two");
    let op = f.ide.service_confirm(q.id).unwrap();
    assert!(matches!(ended(&mut f.ide, op), OperationState::Failed(_)));
    assert!(f.control.invocations.lock().unwrap().is_empty());

    let q = question(&mut f);
    let op = f.ide.service_confirm(q.id).unwrap();
    assert!(matches!(
        ended(&mut f.ide, op),
        OperationState::Completed(_)
    ));
    assert_eq!(
        *f.control.inputs.lock().unwrap(),
        [(BTreeMap::new(), Some("two".to_owned()))]
    );

    // A plan too long to compare is none.
    for bad in [String::new(), "x".repeat(500)] {
        plan(&f, &bad);
        let before = f.ide.service_operations(c).len();
        f.ide
            .service_invoke(c, "clean", &[id("workers/0")])
            .unwrap();
        wait(&mut f.ide, "the refusal", |ide| {
            ide.service_operations(c).len() > before
        });
        assert!(f.ide.service_confirmation().is_none());
    }
    assert_eq!(f.control.invocations.lock().unwrap().len(), 1);
}

#[test]
fn an_action_gets_what_was_filled_in_and_only_that() {
    let mut f = fixture();
    let c = f.allowed(&[ServiceClass::Operate]);
    let node = [id("workers/0")];
    for wrong in [
        BTreeMap::new(),
        BTreeMap::from([("count".to_owned(), "many".to_owned())]),
        BTreeMap::from([
            ("count".to_owned(), "2".to_owned()),
            ("other".to_owned(), "x".to_owned()),
        ]),
    ] {
        assert!(
            f.ide
                .service_invoke_with(c, "scale", &node, &wrong)
                .is_err(),
            "{wrong:?}"
        );
    }
    assert!(f.control.inputs.lock().unwrap().is_empty());
    let input = BTreeMap::from([("count".to_owned(), "3".to_owned())]);
    let Ok(Invoked::Started(op)) = f.ide.service_invoke_with(c, "scale", &node, &input) else {
        panic!("not started");
    };
    ended(&mut f.ide, op);
    assert_eq!(*f.control.inputs.lock().unwrap(), [(input, None)]);
}

/// The files of a service that is added while the window is open already
/// are found too.
#[test]
fn a_service_added_later_finds_its_files() {
    let mut f = fixture();
    let root = f.base.join("app");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("farm.plan"), "").unwrap();
    f.ide.open_workspace(&root).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    f.ide.services_shown(true);
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(f.ide.service_files(KIND).is_empty(), "nothing uses it yet");
    let c = f.allowed(&[ServiceClass::Inspect]);
    wait(&mut f.ide, "the file", |ide| {
        !ide.service_files(KIND).is_empty()
    });
    f.ide.remove_service_connection(c);
    wait(&mut f.ide, "it to go", |ide| {
        ide.service_files(KIND).is_empty()
    });
}

/// Files of the workspace: found in folders that may run programs, given
/// to the provider with what the person chose, and gone with the
/// permission.
#[test]
fn files_of_the_workspace_come_and_go_with_its_permission() {
    let mut f = fixture();
    let root = f.base.join("app");
    std::fs::create_dir_all(root.join("deploy")).unwrap();
    for name in ["farm.plan", "farm.local.plan", "deploy/more.plan"] {
        std::fs::write(root.join(name), "").unwrap();
    }
    let c = f.allowed(&ServiceClass::ALL);
    f.ide.open_workspace(&root).unwrap();
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(f.ide.service_files(KIND).is_empty(), "it is not trusted");
    assert!(f.ide.service_files_held_back(KIND));

    f.ide.set_workspace_trust(true).unwrap();
    assert!(!f.ide.service_files_held_back(KIND));
    wait(&mut f.ide, "the file", |ide| {
        !ide.service_files(KIND).is_empty()
    });
    let found = f.ide.service_files(KIND).remove(0);
    assert_eq!(found.file.label, "farm.plan");
    assert_eq!(found.kind.id, "farm");

    let opened = |f: &mut Fixture, node: &str| {
        f.control.opened.lock().unwrap().clear();
        f.control.open_files.store(true, Ordering::SeqCst);
        f.ide.service_open_detail(c, &id(node));
        let control = Arc::clone(&f.control);
        wait(&mut f.ide, "the file to be used", |_| {
            !control.opened.lock().unwrap().is_empty()
        });
        f.control.open_files.store(false, Ordering::SeqCst);
        f.control.opened.lock().unwrap().remove(0)
    };
    let (_, usual) = opened(&mut f, "workers/1");
    assert_eq!(usual.unwrap().with, [root.join("farm.local.plan")]);

    // What the person chose is theirs, and never in the workspace.
    let choice = BTreeMap::from([
        ("more".to_owned(), "deploy/more.plan\n".to_owned()),
        ("season".to_owned(), "spring".to_owned()),
    ]);
    f.ide
        .service_choose_for_file(KIND, &found.file.id, &choice)
        .unwrap();
    let (_, chosen) = opened(&mut f, "workers/3");
    let chosen = chosen.unwrap();
    assert_eq!(chosen.with, [root.join("deploy/more.plan")]);
    assert_eq!(chosen.settings["season"], "spring");
    let kept = std::fs::read_to_string(f.base.join("config/service-files.toml")).unwrap();
    assert!(kept.contains("spring"), "{kept}");
    assert!(!root.join(".sorite").exists());
    assert!(
        f.ide
            .service_choose_for_file(
                KIND,
                &found.file.id,
                &BTreeMap::from([("more".to_owned(), "../../x".to_owned())]),
            )
            .is_err()
    );

    // A call that uses it ends with the permission.
    f.control.open_files.store(true, Ordering::SeqCst);
    f.control.hold();
    f.ide.service_open_detail(c, &id("workers/2"));
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the file to be used", |_| {
        !control.opened.lock().unwrap().is_empty()
    });
    f.ide.set_workspace_trust(false).unwrap();
    assert!(f.ide.service_files(KIND).is_empty(), "at once");
    // Nobody lets it go: the cancellation ends it.
    f.quiet_but_watched();
    f.control.release();
}
