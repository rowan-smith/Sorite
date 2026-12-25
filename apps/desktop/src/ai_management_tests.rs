//! P4-035A in the native workbench: Agents & Skills, Capabilities and MCP
//! Connections open from the AI menu's commands, work with the keyboard,
//! name every control, and read nothing once closed.

use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::ai_workbench;
use ide_core::guidance::{GuidanceKind, GuidanceView};
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;
use super::kit::{
    Workspace, assert_every_control_named, frames, press, wait_for_label, wait_until,
};

const AI: &str = "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\n";

fn workspace() -> Workspace {
    let skill = |name: &str| format!("---\nname: {name}\ndescription: About {name}.\n---\nBody.\n");
    let mut ws = Workspace::new()
        .settings(AI)
        .file("AGENTS.md", "Use tabs here.\n")
        .file(
            ".mcp.json",
            "{\"mcpServers\":{\"db\":{\"command\":\"x\",\"args\":[\"hunter2\"]}}}",
        );
    for i in 0..60 {
        ws = ws.file(
            &format!(".skills/skill-{i:02}/SKILL.md"),
            &skill(&format!("skill-{i:02}")),
        );
    }
    ws
}

fn command(h: &mut Harness<'static, SoriteApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 3);
}

fn open(h: &mut Harness<'static, SoriteApp>) {
    command(h, "sorite.ai.manageGuidance");
    wait_until(h, "the files and the text", |app| {
        matches!(
            app.ide.guidance(),
            GuidanceView::Ready {
                updating: false,
                ..
            }
        ) && app.ide.guidance_preview().is_some()
    });
    frames(h, 2);
}

fn close_active(h: &mut Harness<'static, SoriteApp>) {
    let group = h.state().shell.groups.active;
    let Some(TabKey::Contributed(tab)) = h.state().shell.active_tab() else {
        panic!("a management tab is active");
    };
    h.state_mut().close_contributed_tab(group, tab, false);
    frames(h, 2);
}

#[test]
fn agent_files_are_browsed_chosen_and_forgotten_on_close() {
    let ws = workspace();
    let mut h = ws.open();
    assert_eq!(h.state().ide.guidance(), GuidanceView::Closed);
    open(&mut h);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Skills (60)");
    wait_for_label(&mut h, "Valid");

    // The arrows move the selection and keep the focus on it, past what
    // the list shows.
    h.get_by_label("skill-00, .skills/skill-00/SKILL.md")
        .click();
    frames(&mut h, 3);
    for _ in 0..40 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        frames(&mut h, 2);
    }
    let selected = h.state().management.guidance.selected.clone().unwrap();
    assert!(
        selected.ends_with(".skills/skill-40/SKILL.md"),
        "{selected}"
    );
    assert!(
        h.get_by_label("skill-40, .skills/skill-40/SKILL.md")
            .is_focused()
    );

    h.get_by_label("Instructions (1)").click();
    wait_until(
        &mut h,
        "its text",
        |app| matches!(app.ide.guidance_preview(), Some(Ok(p)) if &*p.text == "Use tabs here.\n"),
    );
    h.get_by_label("Use in Conversations").click();
    frames(&mut h, 3);
    assert_eq!(h.state().ide.guidance_choices().len(), 1);
    h.get_by_label("AGENTS.md, AGENTS.md, used in conversations");
    // What a message would send, as its preview shows it.
    let id = h
        .state_mut()
        .ide
        .with_ai(|ai, ide| ai.ask(ide, None, ide_core::ai::registry::Purpose::Chat, "Why?"))
        .unwrap();
    let body = h.state().ide.ai().preview().map(|p| {
        assert_eq!(p.id, id);
        p.prepared.body.clone()
    });
    assert!(body.unwrap().contains("Use tabs here."));

    // Another text is another decision.
    std::fs::write(ws.path("AGENTS.md"), "Use spaces.\n").unwrap();
    h.get_by_label("Refresh").click();
    wait_for_label(
        &mut h,
        "The file changed since you reviewed it, so it is left out. Review it and choose it again to use it.",
    );
    h.get_by_label("Stop Using").click();
    frames(&mut h, 2);
    assert!(h.state().ide.guidance_choices().is_empty());

    close_active(&mut h);
    assert_eq!(h.state().ide.guidance(), GuidanceView::Closed);
}

#[test]
fn turning_ai_off_closes_the_reading_and_the_tabs_say_why() {
    let ws = workspace();
    let mut h = ws.open();
    open(&mut h);
    h.state_mut().ide.set_ai_enabled(false);
    frames(&mut h, 3);
    assert_eq!(h.state().ide.guidance(), GuidanceView::Closed);
    for id in [
        ai_workbench::GUIDANCE_TAB,
        ai_workbench::CAPABILITIES_TAB,
        ai_workbench::CONNECTIONS_TAB,
    ] {
        assert!(h.state().ide.presentation().tab_type(id).is_none());
    }
    h.state_mut().ide.set_ai_enabled(true);
    open(&mut h);
}

#[test]
fn capabilities_and_connections_are_shown_and_run_nothing() {
    let ws = workspace();
    let mut h = ws.open();
    let before = h.state().ide.capability_registry().origin_counters();
    command(&mut h, "sorite.ai.showCapabilities");
    assert_every_control_named(h.root().accesskit_node());
    let all = h.state().ide.capability_registry().len();
    h.get_by_label(&format!("{all} of {all}"));
    h.state_mut().management.capabilities.filter = "read_range".into();
    frames(&mut h, 3);
    h.get_by_label("sorite.read_range, Reads source text");
    h.get_by_label("Checked at each call against the run's folders and the sharing settings.");
    let counted = h.state().ide.capability_registry().origin_counters();
    assert_eq!(counted, before, "looking is not using");

    // Withdrawn while shown: gone, not greyed out.
    h.state_mut().ide.unregister_capability("sorite.read_range");
    wait_for_label(&mut h, &format!("0 of {}", all - 1));

    command(&mut h, "sorite.ai.showConnections");
    assert_every_control_named(h.root().accesskit_node());
    assert!(h.state().ide.mcp_files().is_none());
    h.get_by_label("Look at the Project's File").click();
    wait_until(&mut h, "the file", |app| app.ide.mcp_files().is_some());
    frames(&mut h, 2);
    h.get_by_label(
        "db: Starts a program. Hidden values: 2. Sorite does not know whether another client uses it.",
    );
    let tree = super::kit::outline(h.root().accesskit_node()).join("\n");
    assert!(!tree.contains("hunter2"));
    close_active(&mut h);
    assert!(h.state().ide.mcp_files().is_none());
}

#[test]
fn a_narrow_window_puts_the_details_below_the_list() {
    let ws = workspace();
    let mut h = ws.open_sized(egui::vec2(760.0, 700.0)); // not a size: a small window
    open(&mut h);
    let row = h.get_by_label("skill-00, .skills/skill-00/SKILL.md").rect();
    let edit = h.get_by_label("Edit File").rect();
    assert!(edit.top() > row.bottom());
    assert_eq!(h.state().management.guidance.kind, GuidanceKind::Skill);
}
