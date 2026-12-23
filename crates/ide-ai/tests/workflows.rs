//! Workflows are data (PF-015): the eleven built-in commands keep their
//! titles, prompts, routes and context recipes exactly. The fixture was
//! written from the enum-based commands before they became data; set
//! `UPDATE_WORKFLOWS=1` to rewrite it after a deliberate change.

use ide_ai::commands::{AiCommand, CommandSite};

fn sites() -> Vec<(&'static str, CommandSite)> {
    vec![
        ("nothing", CommandSite::default()),
        (
            "document",
            CommandSite {
                document: Some(7),
                line: Some(12),
                has_selection: false,
                last_run: None,
                profile: None,
                ..CommandSite::default()
            },
        ),
        (
            "selection",
            CommandSite {
                document: Some(7),
                line: Some(3),
                has_selection: true,
                last_run: None,
                profile: None,
                ..CommandSite::default()
            },
        ),
        (
            "selection-and-run",
            CommandSite {
                document: Some(7),
                line: None,
                has_selection: true,
                last_run: Some(4),
                profile: None,
                ..CommandSite::default()
            },
        ),
        (
            "run-only",
            CommandSite {
                document: None,
                line: None,
                has_selection: false,
                last_run: Some(4),
                profile: None,
                ..CommandSite::default()
            },
        ),
    ]
}

fn render() -> String {
    let mut out = String::new();
    for command in AiCommand::ALL {
        out.push_str(&format!("## {}\n", command.title()));
        out.push_str(&format!(
            "purpose: {}\nproposes_edits: {}\ndebugger: {}\nquestion: {}\n",
            command.purpose().label(),
            command.proposes_edits(),
            command.is_debugger(),
            command.question()
        ));
        for (name, site) in sites() {
            out.push_str(&format!("{name}: {:?}\n", command.context(&site)));
        }
        out.push('\n');
    }
    out
}

#[test]
fn built_in_workflows_keep_their_prompts_and_recipes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/workflows.txt");
    let now = render();
    if std::env::var_os("UPDATE_WORKFLOWS").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    let recorded = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    assert_eq!(recorded, now, "workflow snapshot changed");
}

/// The workflows 036 added are registry entries with read-only recipes:
/// none proposes edits, calls tools or shares the debugger, and each says
/// what it needs when the site lacks it.
#[test]
fn the_036_workflows_read_only_and_say_what_they_need() {
    use ide_ai::host::ContextRequest;
    use ide_ai::workflows::Workflows;
    let registry = Workflows::built_in();
    let get = |id: &str| registry.get(id).cloned().expect(id);
    for id in [
        "sorite.workflow.generateCommitMessage",
        "sorite.workflow.explainConflict",
        "sorite.workflow.explainCoverage",
        "sorite.workflow.explainProfile",
        "sorite.workflow.explainDependencies",
        "sorite.workflow.explainArtifact",
    ] {
        let w = get(id);
        assert!(
            !w.proposes_edits() && w.tools.is_empty() && !w.is_debugger(),
            "{id}"
        );
    }
    let nothing = CommandSite::default();
    assert_eq!(
        get("sorite.workflow.generateCommitMessage").context(&nothing),
        Ok(vec![ContextRequest::VcsChanges])
    );
    assert_eq!(
        get("sorite.workflow.explainConflict").context(&nothing),
        Err("open a document first".into())
    );
    assert_eq!(
        get("sorite.workflow.explainCoverage").context(&nothing),
        Ok(vec![
            ContextRequest::Coverage { run: None },
            ContextRequest::TestResults { project: None }
        ])
    );
    assert_eq!(
        get("sorite.workflow.explainProfile").context(&nothing),
        Err("record or import a profile first".into())
    );
    let profiled = CommandSite {
        profile: Some(3),
        ..CommandSite::default()
    };
    assert_eq!(
        get("sorite.workflow.explainProfile").context(&profiled),
        Ok(vec![ContextRequest::Profile { profile: 3 }])
    );
    assert!(
        get("sorite.workflow.explainProfile")
            .instruction
            .contains("hypothesis")
    );
    assert_eq!(
        get("sorite.workflow.explainDependencies").context(&nothing),
        Err("open a file of a project whose dependencies Sorite reads".into())
    );
    assert_eq!(
        get("sorite.workflow.explainArtifact").context(&nothing),
        Err("open and inspect a compiled artifact first".into())
    );
    let placed = CommandSite {
        project: Some("app".into()),
        artifact: Some(7),
        ..CommandSite::default()
    };
    assert_eq!(
        get("sorite.workflow.explainDependencies").context(&placed),
        Ok(vec![ContextRequest::Dependencies {
            project: "app".into()
        }])
    );
    assert_eq!(
        get("sorite.workflow.explainArtifact").context(&placed),
        Ok(vec![ContextRequest::Artifact {
            artifact: 7,
            document: None
        }])
    );
    for id in [
        "sorite.workflow.explainDependencies",
        "sorite.workflow.explainArtifact",
    ] {
        let instruction = &get(id).instruction;
        assert!(instruction.contains("hypothesis"), "{id}");
    }
    assert!(
        get("sorite.workflow.explainDependencies")
            .instruction
            .contains("never call an incomplete audit clean")
    );
}

/// The P4-034 workflows are registry entries composed of registered
/// context sources: the evidence review and the architecture explanation
/// read only, documentation is a reviewed proposal; none calls tools.
#[test]
fn the_evidence_workflows_compose_registered_sources() {
    use ide_ai::host::ContextRequest;
    use ide_ai::workflows::Workflows;
    let registry = Workflows::built_in();
    let get = |id: &str| registry.get(id).cloned().expect(id);
    let review = get("sorite.workflow.reviewWithEvidence");
    assert!(!review.proposes_edits() && review.tools.is_empty() && !review.is_debugger());
    assert!(review.instruction.contains("Hypothesis:"));
    let nothing = CommandSite::default();
    assert_eq!(
        review.context(&nothing),
        Ok(vec![
            ContextRequest::VcsChanges,
            ContextRequest::Diagnostics { document: None },
            ContextRequest::AffectedTests,
        ])
    );
    let architecture = get("sorite.workflow.explainArchitecture");
    assert!(!architecture.proposes_edits() && architecture.tools.is_empty());
    assert_eq!(
        architecture.context(&nothing),
        Ok(vec![
            ContextRequest::Projects,
            ContextRequest::Frameworks { project: None },
        ])
    );
    let document = get("sorite.workflow.documentCode");
    assert!(document.proposes_edits() && document.tools.is_empty());
    assert_eq!(
        document.context(&nothing),
        Err("open a document first".into())
    );
}
