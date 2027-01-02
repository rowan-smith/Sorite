//! Test Lab (`sorite.test-lab`, P4E-014): the host's side. The results are
//! those that the test explorer keeps, and it runs the tests. What they say
//! is worked out in `ide-test-lab` when the window shows them.

use ide_languages::testing::TestKind;

use super::Ide;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::extensions::settings::SettingData;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::test_explorer::{TestNode, TestStatus};
use ide_contracts::Origin;
use ide_test_lab::{Outcome, Recorded};

/// What the workbench asks about results.
pub use ide_test_lab as tools;

pub const EXTENSION: &str = "sorite.test-lab";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.test-lab.results";
pub const SHOW: &str = "sorite.test-lab.show";
/// Shows what is known of the test at the caret.
pub const INVESTIGATE: &str = "sorite.test-lab.investigate";
const COMMANDS: [(&str, &str); 2] = [
    (SHOW, "Show Test Lab"),
    (INVESTIGATE, "Investigate Test at Cursor"),
];

/// A node's results as Test Lab reads them, oldest first.
pub fn recorded(node: &TestNode) -> Vec<Recorded<'_>> {
    (node.records.iter())
        .map(|r| Recorded {
            outcome: match r.status {
                TestStatus::Passed => Outcome::Passed,
                TestStatus::Failed | TestStatus::Errored => Outcome::Failed,
                TestStatus::Skipped | TestStatus::Unknown => Outcome::Skipped,
            },
            ms: r.duration_ms,
            at: r.at,
            code: r.code,
            revision: r.revision.as_deref(),
            with: r.with,
            message: r.message.as_deref(),
        })
        .collect()
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Test Lab".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn test_lab_on(&self) -> bool {
        self.test_lab
    }

    /// Register the window and the commands while the extension is on. The
    /// results are not its own and stay when it goes.
    pub(crate) fn test_lab_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.test_lab {
            return;
        }
        self.test_lab = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Test", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Test Lab command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Test Lab view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.stop_repeated_tests();
        }
    }

    /// The tests that have results, with their project.
    pub fn tests_with_results(&self) -> impl Iterator<Item = (&str, &TestNode)> {
        let all = self.test_explorer.all_nodes();
        all.filter(|(_, n)| n.item.kind == TestKind::Test && !n.records.is_empty())
    }

    /// Whether another test than `id` is in the suite `parent` of `project`,
    /// or without one, anywhere in the project.
    pub fn has_other_tests(&self, project: &str, id: &str, parent: Option<&str>) -> bool {
        self.test_explorer.all_nodes().any(|(p, n)| {
            p == project
                && n.item.kind == TestKind::Test
                && n.item.id != id
                && parent.is_none_or(|parent| n.item.parent.as_deref() == Some(parent))
        })
    }

    /// How much slower a test has to be to be named, in percent.
    pub fn test_lab_slower(&self) -> u32 {
        match (self.extension_setting(EXTENSION, "slower", None)).map(|s| s.value) {
            Some(SettingData::Integer(n)) => u32::try_from(n).unwrap_or(30),
            _ => 30,
        }
    }

    /// The test at or above the caret: its project and id.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn test_lab_at(&self, doc: DocumentId) -> Result<(String, String), String> {
        let (project, item) = crate::command_handlers::test_at_cursor(self, doc)?;
        match item.kind {
            TestKind::Test => Ok((project, item.id)),
            TestKind::Suite => Err("Put the caret in a test, not in front of the first one".into()),
        }
    }
}
