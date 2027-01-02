//! The rows of the Accessibility window (P4E-046).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use ide_core::accessibility::{Audit, Compared, LookedAt, RULES, Told};
use ide_workbench::model::accessibility::{AccessibilityModel, List, gaps, summary};

fn told(rule: &str, line: u32, sure: bool, excerpt: &str) -> Told {
    Told {
        rule: RULES.iter().find(|r| r.id == rule).unwrap(),
        line,
        character: 2,
        message: format!("About {excerpt}"),
        sure,
        allowed: None,
        fixes: Vec::new(),
        excerpt: excerpt.into(),
        new: false,
    }
}

fn audit() -> Audit {
    let file = |label: &str, found| LookedAt {
        path: PathBuf::from("/site").join(label),
        label: label.into(),
        found,
    };
    Audit {
        at: SystemTime::UNIX_EPOCH,
        roots: vec!["/site".into()],
        files: vec![
            file(
                "a.html",
                vec![
                    told("heading-order", 1, false, "<h3>"),
                    told("image-alt", 4, true, "<img>"),
                    told("image-alt", 8, true, "<img>"),
                    Told {
                        allowed: Some("It is a test".into()),
                        ..told("link-name", 9, true, "<a>")
                    },
                ],
            ),
            file(
                "b.vue",
                vec![Told {
                    new: true,
                    ..told("image-alt", 0, true, "<img src=b>")
                }],
            ),
        ],
        looked: BTreeMap::from([("html".into(), 3), ("vue".into(), 1)]),
        unread: 1,
        partly: 0,
        hidden: 2,
        more: 0,
        cut: None,
        before: Some(Compared {
            at: SystemTime::UNIX_EPOCH,
            new: 1,
            gone: Vec::new(),
        }),
    }
}

fn said(model: &AccessibilityModel) -> Vec<String> {
    let all = model.rows().iter();
    all.map(|r| format!("{}{}", "  ".repeat(r.level - 1), r.said()))
        .collect()
}

#[test]
fn findings_are_listed_by_rule_and_can_be_narrowed() {
    let audit = Arc::new(audit());
    assert_eq!(
        summary(&audit),
        "4 files: 3 wrong, 1 to look at, 1 allowed. Since the last look: 1 new, 0 gone."
    );
    assert_eq!(
        gaps(&audit),
        [
            "1 file is over 2 MiB, or could not be read.",
            "2 findings are hidden by your settings."
        ]
    );
    let mut model = AccessibilityModel::default();
    model.view(&audit);
    assert_eq!(
        said(&model),
        [
            "Image without a text, 3, WCAG 1.1.1",
            "  About <img>, a.html:5",
            "  About <img>, a.html:9",
            "  About <img src=b>, b.vue:1, new",
            "Heading leaves out a level, 1",
            "  About <h3>, a.html:2",
        ]
    );
    model.new = true;
    model.view(&audit);
    assert_eq!(model.rows().len(), 2);
    model.new = false;
    model.list = List::ToLookAt;
    model.view(&audit);
    assert_eq!(model.rows()[1].said(), "About <h3>, a.html:2");
    model.list = List::Allowed;
    model.view(&audit);
    assert_eq!(
        model.rows()[1].said(),
        "About <a>, a.html:10, allowed: It is a test"
    );
    model.list = List::All;
    model.filter = "B.VUE".into();
    model.view(&audit);
    assert_eq!(model.rows().len(), 2);
}

#[test]
fn the_chosen_finding_stays_chosen() {
    let first = Arc::new(audit());
    let mut model = AccessibilityModel::default();
    model.view(&first);
    assert!(model.detail().is_none());
    model.step(1);
    assert!(model.detail().unwrap().finding.is_none());
    model.step(1);
    model.step(1);
    let detail = model.detail().unwrap();
    assert_eq!(detail.about, "WCAG 2.2, 1.1.1. Rules version 1.");
    let found = detail.finding.unwrap();
    assert_eq!((found.place.as_str(), found.at), ("a.html:9", (8, 2)));

    // The line moved, and another rule is there.
    let mut second = audit();
    second.files[0].found[2].line = 20;
    model.view(&Arc::new(second));
    assert_eq!(model.detail().unwrap().finding.unwrap().place, "a.html:21");

    // Closed: what is in it is not chosen any more, but the rule can be.
    let rule = model.rows()[0].clone();
    model.toggle(&rule);
    model.view(&first);
    assert!(model.detail().is_none());
    assert_eq!(model.rows()[0].expanded, Some(false));
}
