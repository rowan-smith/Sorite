//! Views, tabs and status items an extension describes in its manifest
//! (P4-035, manifest format 6): installed, shown, asked with the
//! extension's own permissions, and gone when it is off.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::capabilities::CallTicket;
use ide_core::commands::{CommandState, MenuLocation};
use ide_core::config::ConfigPaths;
use ide_core::contracts::{ExtensionId, Origin};
use ide_core::documents::DocumentId;
use ide_core::extension_disable::DisableChoice;
use ide_core::extension_packages::check_report;
use ide_core::extension_surfaces::{Opens, opens};
use ide_core::extensions::{Lifecycle, package};
use ide_core::presentation::{
    BadgeData, Dock, StatusData, StatusText, TreePage, ViewContent, ViewData, ViewModelKind,
};
use ide_core::runconfig::Scope;
use ide_core::{CommandOutcome, Ide, IdeOptions};

const ID: &str = "example.team-desk";
const SCHEMA: &str = "schemas/release.json";

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces/team-desk")
}

struct Fixture {
    dir: tempfile::TempDir,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    Fixture { dir, ide }
}

impl Fixture {
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.ide.extension_package().is_busy() {
            self.ide.poll(Instant::now());
            assert!(Instant::now() < deadline, "the package is still busy");
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    /// Pack `folder` and install it.
    fn install(&mut self, folder: &Path) {
        let out = tempfile::tempdir_in(self.dir.path()).unwrap();
        let (path, _) = package::build(folder, out.path()).unwrap();
        self.ide.check_extension_package(&path).unwrap();
        self.settle();
        self.ide
            .install_extension_package(DisableChoice {
                disable_dependents: true,
                stop_operations: true,
            })
            .unwrap();
        self.settle();
        self.ide.dismiss_extension_package();
    }

    /// The example with `change` applied to its manifest, as version 1.0.1.
    fn changed(&self, change: impl Fn(String) -> String) -> PathBuf {
        let folder = self.dir.path().join("changed");
        std::fs::create_dir_all(&folder).unwrap();
        let text = std::fs::read_to_string(example().join("extension.toml"))
            .unwrap()
            // A Windows checkout may end lines with `\r\n`.
            .replace("\r\n", "\n");
        let text = change(text).replacen("version = \"1.0.0\"", "version = \"1.0.1\"", 1);
        std::fs::write(folder.join("extension.toml"), text).unwrap();
        std::fs::create_dir_all(folder.join("schemas")).unwrap();
        std::fs::copy(example().join(SCHEMA), folder.join(SCHEMA)).unwrap();
        folder
    }

    fn view(&mut self, id: &str) -> Result<TreePage, String> {
        let ticket = self.ide.request_view_data(id, None)?;
        self.wait(|ide| match ide.view_data(id, ticket) {
            ViewData::Pending => None,
            ViewData::Ready(page) => Some(Ok(page)),
            ViewData::Failed(why) => Some(Err(why)),
        })
    }

    fn wait<T>(&mut self, mut done: impl FnMut(&mut Ide) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(t) = done(&mut self.ide) {
                return t;
            }
            assert!(Instant::now() < deadline, "no answer");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn status(&mut self, id: &str, ticket: CallTicket) -> Result<String, String> {
        self.wait(|ide| match ide.status_text(id, ticket) {
            StatusData::Pending => None,
            StatusData::Ready { text, .. } => Some(Ok(text)),
            StatusData::Failed(why) => Some(Err(why)),
        })
    }
}

fn origin() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse(ID).unwrap(),
    }
}

#[test]
fn the_example_passes_its_check_and_bad_queries_do_not() {
    let (report, passed) = check_report(&example());
    assert!(passed, "{report}");
    let f = fixture();
    for (from, to, why) in [
        (
            "sorite.toolchain_snapshot",
            "sorite.no_such_query",
            "no capability",
        ),
        // It needs a file, which a view cannot name.
        ("sorite.toolchain_snapshot", "sorite.outline", "path"),
        // It proposes a change: not something to look at.
        (
            "sorite.toolchain_snapshot",
            "sorite.propose_edit",
            "not callable as a query",
        ),
    ] {
        let folder = f.changed(|t| t.replace(from, to));
        let (report, passed) = check_report(&folder);
        assert!(!passed && report.contains(why), "{to}: {report}");
    }
}

/// What the manifest writes is shown as written, without a permission,
/// and asking for it is what wakes the extension.
#[test]
fn written_content_is_shown_and_needs_no_permission() {
    let mut f = fixture();
    f.install(&example());
    assert!(f.ide.extensions().consent_request(ID).is_some());
    let refused = f.ide.presentation().view("example.team-desk/release");
    assert!(refused.is_none(), "nothing before the person agrees");

    f.ide.grant_extension(ID, true).unwrap();
    let view = f
        .ide
        .presentation()
        .view("example.team-desk/release")
        .unwrap()
        .clone();
    assert_eq!(
        (view.default_dock, view.icon.as_deref()),
        (Dock::Right, Some("check"))
    );
    assert_eq!(
        view.content,
        ViewContent::Packaged {
            model: ViewModelKind::Tree
        }
    );
    assert_eq!(view.origin, origin());
    assert_eq!(
        f.ide.extensions().get(ID).unwrap().lifecycle,
        Lifecycle::Inactive,
        "registered, not started"
    );

    let page = f.view("example.team-desk/release").unwrap();
    assert_eq!(
        f.ide.extensions().get(ID).unwrap().lifecycle,
        Lifecycle::Active
    );
    assert_eq!(page.attribution, "extension example.team-desk");
    assert!(!page.truncated);
    let labels: Vec<(&str, usize)> = page
        .rows
        .iter()
        .map(|r| (r.label.as_str(), r.children.len()))
        .collect();
    assert_eq!(
        labels,
        [("Before the release", 3), ("After the release", 1)]
    );
    // A row's command goes by its own title, not one the row gives it.
    let before = &page.rows[0].children;
    let actions = |i: usize| {
        let a = &before[i].actions[0];
        (a.title.as_str(), a.command.as_str())
    };
    assert_eq!(before[0].id, "save");
    assert_eq!(actions(0), ("Save All", "file.saveAll"));
    assert_eq!(
        actions(2),
        ("Insert Changelog Entry", "example.team-desk/insert-entry")
    );

    // The tab: a table with its headings.
    let ticket = f
        .ide
        .request_tab_data("example.team-desk/owners", "", None)
        .unwrap();
    let ViewData::Ready(page) = f.ide.tab_data("example.team-desk/owners", ticket) else {
        panic!("written content is at hand");
    };
    assert_eq!(page.columns, ["Area", "Owner", "Channel"]);
    assert_eq!(page.rows.len(), 3);
}

/// Queries run with what the extension was granted: the answers arrive
/// with the permission, and without it the refusal says why.
#[test]
fn a_query_is_asked_with_the_extensions_own_permissions() {
    let mut f = fixture();
    f.install(&example());
    f.ide.grant_extension(ID, true).unwrap();
    let page = f.view("example.team-desk/tools").unwrap();
    assert!(page.rows.is_empty() && page.text.is_some());

    let item = "example.team-desk/problems";
    let descriptor = f.ide.presentation().status_item(item).unwrap();
    assert!(matches!(&descriptor.text, StatusText::Capability(q) if q == "sorite.problem_counts"));
    assert_eq!(
        descriptor.command.as_deref(),
        Some("example.team-desk/show-release")
    );
    let ticket = f.ide.request_status_text(item).unwrap();
    assert_eq!(f.status(item, ticket).unwrap(), "Release blockers: 0");
    let ticket = f
        .ide
        .request_view_badge("example.team-desk/release")
        .unwrap();
    let badge = f.wait(|ide| match ide.view_badge(ticket) {
        BadgeData::Pending => None,
        other => Some(other),
    });
    assert_eq!(badge, BadgeData::Ready(None), "no problems, no badge");

    // The same surfaces without asking for the permission.
    let mut f = fixture();
    let folder = f.changed(|t| {
        let from = t.find("[[permissions]]").unwrap();
        let to = t.find("# --- a tool window").unwrap();
        format!("{}{}", &t[..from], &t[to..])
    });
    f.install(&folder);
    assert!(f.view("example.team-desk/release").is_ok());
    let why = f.view("example.team-desk/tools").unwrap_err();
    assert!(why.contains("workspace.structure"), "{why}");
    let refused = match f.ide.request_status_text(item) {
        Ok(ticket) => f.status(item, ticket),
        Err(why) => Err(why),
    };
    assert!(refused.is_err());
}

/// Commands open the extension's own surfaces, and stand together in a
/// menu after the built-in groups.
#[test]
fn commands_open_surfaces_and_group_in_menus() {
    let mut f = fixture();
    f.install(&example());
    f.ide.grant_extension(ID, true).unwrap();
    let open = |id: &str| opens(f.ide.commands(), id);
    assert_eq!(
        open("example.team-desk/show-release"),
        Some(Opens::View("example.team-desk/release".into()))
    );
    assert_eq!(
        open("example.team-desk/show-owners"),
        Some(Opens::Tab("example.team-desk/owners".into()))
    );
    assert_eq!(open("example.team-desk/insert-entry"), None);
    assert_eq!(open("file.saveAll"), None);
    assert_eq!(
        f.ide
            .execute_command("example.team-desk/show-owners", None)
            .unwrap(),
        CommandOutcome::NotHandledByCore,
        "the window opens it"
    );
    let state = CommandState {
        workspace: true,
        ..CommandState::default()
    };
    let menu = f
        .ide
        .commands()
        .context_menu(MenuLocation::ExplorerContext, &state);
    let last = menu.last().unwrap();
    assert_eq!(last.id, "example.team-desk/show-owners");
    assert_eq!(last.group, "example.team-desk/Team");
}

/// Turning the extension off takes everything away; a new version changes
/// what changed and leaves the rest as it is.
#[test]
fn surfaces_follow_the_extension() {
    let mut f = fixture();
    f.install(&example());
    f.ide.grant_extension(ID, true).unwrap();
    assert_eq!(f.ide.presentation().ids_of(&origin()).len(), 4);
    f.view("example.team-desk/release").unwrap();

    f.ide.set_extension_enabled(ID, false).unwrap();
    assert!(f.ide.presentation().ids_of(&origin()).is_empty());
    assert!(f.view("example.team-desk/release").is_err());
    f.ide.set_extension_enabled(ID, true).unwrap();
    assert_eq!(f.ide.presentation().ids_of(&origin()).len(), 4);

    // The new version drops the tools view and renames the other.
    let folder = f.changed(|t| {
        let from = t.find("[[contributes.views]]\nid = \"tools\"").unwrap();
        let to = t.find("# --- a tab in the editor area").unwrap();
        format!("{}{}", &t[..from], &t[to..]).replace("\"Release Steps\"", "\"Release List\"")
    });
    f.install(&folder);
    let _ = f.ide.grant_extension(ID, true);
    let p = f.ide.presentation();
    assert!(p.view("example.team-desk/tools").is_none());
    assert_eq!(
        p.view("example.team-desk/release").unwrap().title,
        "Release List"
    );
    assert_eq!(p.ids_of(&origin()).len(), 3);
}

/// `doc`'s schema and why it is not used, once its reason contains
/// `want` (`None`: once it has no schema).
fn schema_of(f: &mut Fixture, doc: DocumentId, want: Option<&str>) -> (String, Option<String>) {
    let want = want.map(str::to_owned);
    f.wait(|ide| {
        let status = ide.schema_status(doc);
        match (&want, status) {
            (None, None) => Some((String::new(), None)),
            (Some(w), Some(s)) if s.provenance.contains(w.as_str()) => {
                Some((format!("{} ({})", s.name, s.provenance), s.problem))
            }
            _ => None,
        }
    })
}

/// A schema of the package checks the files it names, after everything a
/// file already has, and is gone with the extension.
#[test]
fn a_packaged_schema_checks_the_files_it_names() {
    let mut f = fixture();
    let root = f.ide.roots()[0].root().to_path_buf();
    std::fs::write(root.join("release.yaml"), "version: 2.4.0\nchannel: beta\n").unwrap();
    std::fs::write(root.join("notes.yaml"), "channel: beta\n").unwrap();
    let plan = f.ide.open_file(&root.join("release.yaml")).unwrap();
    let notes = f.ide.open_file(&root.join("notes.yaml")).unwrap();
    schema_of(&mut f, plan, None);

    // Open files follow an extension that arrives later.
    f.install(&example());
    f.ide.grant_extension(ID, true).unwrap();
    let (name, problem) = schema_of(&mut f, plan, Some(ID));
    assert_eq!(
        name,
        "Team release plan (from the extension example.team-desk for `release.yaml`)"
    );
    assert_eq!(problem, None);
    f.wait(|ide| {
        ide.document(plan)?
            .diagnostics
            .iter()
            .any(|d| d.message.contains("\"preview\", \"stable\""))
            .then_some(())
    });
    assert!(f.ide.schema_status(notes).is_none(), "not one of its files");

    // A changed file is not the one that was installed.
    let folder = f
        .ide
        .extensions()
        .get(ID)
        .map(|r| match &r.source {
            ide_core::extensions::ExtensionSource::User(p) => PathBuf::from(p),
            ide_core::extensions::ExtensionSource::Bundled => panic!("installed"),
        })
        .unwrap();
    std::fs::write(folder.join(SCHEMA), "{}").unwrap();
    // Another modification time, whatever the file system's resolution.
    std::fs::File::options()
        .write(true)
        .open(folder.join(SCHEMA))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(10))
        .unwrap();
    std::fs::write(root.join("release.toml"), "version = \"1\"\n").unwrap();
    let other = f.ide.open_file(&root.join("release.toml")).unwrap();
    let (_, problem) = schema_of(&mut f, other, Some(ID));
    assert!(
        problem
            .as_deref()
            .is_some_and(|p| p.contains("not the file the package came with")),
        "{problem:?}"
    );

    f.ide.set_extension_enabled(ID, false).unwrap();
    schema_of(&mut f, plan, None);
}

/// A template is a filled-in form: offered, never saved or run by the
/// extension.
#[test]
fn a_run_template_is_offered_and_saved_only_by_the_person() {
    let mut f = fixture();
    assert!(f.ide.run_configuration_templates().is_empty());
    f.install(&example());
    f.ide.grant_extension(ID, true).unwrap();
    let offered = f.ide.run_configuration_templates();
    assert_eq!(offered.len(), 1);
    let t = &offered[0];
    assert_eq!(
        (t.extension.as_str(), t.config.id.as_str()),
        (ID, "preview-notes")
    );
    assert_eq!(t.config.program.as_deref(), Some("python3"));
    assert!(f.ide.run_configurations().is_empty(), "nothing is saved");

    let config = t.config.clone();
    f.ide
        .save_run_configuration(config.clone(), Scope::Private, None)
        .unwrap();
    // The next one has an id of its own.
    assert_eq!(
        f.ide.run_configuration_templates()[0].config.id,
        "preview-notes-2"
    );
    f.ide.set_extension_enabled(ID, false).unwrap();
    assert!(f.ide.run_configuration_templates().is_empty());
    assert_eq!(
        f.ide.run_configuration("preview-notes").map(|e| &e.config),
        Some(&config),
        "what the person saved is theirs"
    );
}

/// One entry that cannot be used is reported; the others stay.
#[test]
fn unusable_schemas_and_templates_are_reported_and_left_out() {
    let mut f = fixture();
    for (from, to, why) in [
        (
            "{ file = \"schemas/release.json\" }",
            "{ bundled = \"nope\" }",
            "no built-in schema `nope`",
        ),
        (
            "schemas/release.json",
            "schemas/other.json",
            "schemas/other.json is missing",
        ),
        ("cwd = \"notes\"", "cwd = \"../notes\"", "must be relative"),
        (
            "program = \"python3\"",
            "program = \"../../tool\"",
            "a path inside the folder",
        ),
        (
            "program = \"python3\"",
            "program = \"/bin/sh\"",
            "a path inside the folder",
        ),
        (
            "cwd = \"notes\"",
            "env = [{ name = \"API_TOKEN\", value = \"hunter2\" }]",
            "API_TOKEN",
        ),
    ] {
        let folder = f.changed(|t| {
            assert!(t.contains(from), "{from}");
            t.replacen(from, to, 1)
        });
        let (report, passed) = check_report(&folder);
        assert!(!passed && report.contains(why), "{to}: {report}");
    }
    // Installed anyway, the rest of the extension works.
    let folder = f.changed(|t| t.replacen("program = \"python3\"", "program = \"/bin/sh\"", 1));
    f.install(&folder);
    f.ide.grant_extension(ID, true).unwrap();
    assert!(f.ide.run_configuration_templates().is_empty());
    let history = &f.ide.extensions().get(ID).unwrap().history;
    assert!(
        history
            .iter()
            .any(|e| format!("{e:?}").contains("run template `preview-notes`")),
        "{history:?}"
    );
    assert!(f.view("example.team-desk/release").is_ok());
}
