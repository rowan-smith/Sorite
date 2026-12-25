//! Views, tabs and status items an extension describes in its manifest
//! (P4-035, manifest format 6): installed, shown, asked with the
//! extension's own permissions, and gone when it is off.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::capabilities::CallTicket;
use ide_core::commands::{CommandState, MenuLocation};
use ide_core::config::ConfigPaths;
use ide_core::contracts::{ExtensionId, Origin};
use ide_core::extension_disable::DisableChoice;
use ide_core::extension_packages::check_report;
use ide_core::extension_surfaces::{Opens, opens};
use ide_core::extensions::{Lifecycle, package};
use ide_core::presentation::{
    BadgeData, Dock, StatusData, StatusText, TreePage, ViewContent, ViewData, ViewModelKind,
};
use ide_core::{CommandOutcome, Ide, IdeOptions};

const ID: &str = "example.team-desk";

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
        let text = std::fs::read_to_string(example().join("extension.toml")).unwrap();
        let text = change(text).replacen("version = \"1.0.0\"", "version = \"1.0.1\"", 1);
        std::fs::write(folder.join("extension.toml"), text).unwrap();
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
