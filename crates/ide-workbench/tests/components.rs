//! What the Components window lists of a React project, as the core read it
//! (P4E-031). No window.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::components::{Known, REACT, Wanted};
use ide_core::config::ConfigPaths;
use ide_core::frameworks::ReportState;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::component_tree::{ComponentsModel, List, summary};

const FILES: [(&str, &str); 4] = [
    ("package.json", r#"{"dependencies":{"react":"^19.0.0"}}"#),
    (
        "main.tsx",
        "import { App } from './App';\nrender(<App/>);\n",
    ),
    (
        "App.tsx",
        r#"import { createContext, useContext } from "react";
import { Button as Press } from "./Button";
import { Table } from "grid";
const Theme = createContext("light");
export const App = () => <Theme.Provider value="x">{rows.map(r => <Line row={r}/>)}<Table/></Theme.Provider>;
function Line({ row }: { row: Row; last?: boolean }) { const t = useContext(Theme); return row ? <Press kind="a" {...t}/> : <Line row={row}/>; }
export function Left() { return <p/>; }
"#,
    ),
    (
        "Button.tsx",
        "export function Button({ kind = 'b', ...rest }) { return <button/>; }\n",
    ),
];

fn read(root: &Path, config: &Path) -> Arc<Known> {
    std::fs::create_dir_all(root).unwrap();
    for (name, text) in FILES {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.set_extension_enabled(REACT, true).unwrap();
    ide.open_workspace(root).unwrap();
    ide.request_projects().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    let wait = |ide: &mut Ide, done: &dyn Fn(&Ide) -> bool| {
        while !done(ide) {
            assert!(Instant::now() < end, "timed out");
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
        }
    };
    wait(&mut ide, &|ide| !ide.component_projects().is_empty());
    let (project, _) = ide.component_projects().remove(0);
    ide.request_framework_facts(&project).unwrap();
    wait(&mut ide, &|ide| {
        ide.framework_report()
            .is_some_and(|r| r.state == ReportState::Done)
    });
    Arc::clone(ide.components().unwrap())
}

fn lines(model: &ComponentsModel) -> Vec<String> {
    let all = model.rows().iter();
    all.map(|r| {
        let sign = match r.expanded {
            Some(true) => "-",
            Some(false) => "+",
            None => " ",
        };
        format!("{}{sign}{}", "  ".repeat(r.level - 1), r.said())
    })
    .collect()
}

#[test]
fn a_project_is_a_tree_a_list_and_contexts() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let known = read(&base.join("shop"), &base.join("config"));
    assert_eq!(
        summary(&known),
        "4 components, 1 context in 3 files. Read from the source; nothing was run."
    );
    let mut model = ComponentsModel::default();
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "-App, main.tsx",
            "   gives Theme",
            "  +Line, for each of several",
            "   Table, of grid",
            " Left, nobody was found who uses it",
        ]
    );
    let line = model.rows()[2].clone();
    assert!(line.go.as_ref().unwrap().path.ends_with("App.tsx"));
    model.toggle(&line);
    model.view(&known);
    assert_eq!(
        lines(&model)[2..5],
        [
            "  -Line, for each of several",
            "     Button, as Press, on a condition",
            "     Line, on a condition, again, in a circle",
        ]
    );
    model.choose(&model.rows()[3].clone());
    model.up();
    assert!(model.is_chosen(&model.rows()[2]));
    model.step(-5);
    assert!(model.is_chosen(&model.rows()[0]));

    model.list = List::All;
    model.unused = true;
    model.view(&known);
    assert_eq!(lines(&model), ["+Left, function, App.tsx"]);
    model.unused = false;
    model.filter = "but".into();
    model.view(&known);
    assert_eq!(lines(&model), ["+Button, function, Button.tsx"]);

    model.list = List::Contexts;
    model.filter.clear();
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "-Theme, App.tsx",
            "  -Given By, 1",
            "     App",
            "  -Read By, 1",
            "     Line, App.tsx",
        ]
    );

    let at = |name: &str| known.all.items.iter().position(|i| i.name == name).unwrap();
    model.show(Some(Wanted {
        name: "Button".into(),
        items: vec![at("Button"), at("Line")],
    }));
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "-Button, function, Button.tsx",
            "   Open it, Button.tsx:1",
            "  -Can Be Given, 2",
            "     kind, optional, otherwise 'b'",
            "     More: ...rest, not read",
            "  -Used By, 1",
            "     Line, on a condition, with kind, …",
            "-Line, function, App.tsx",
            "   Open it, App.tsx:6",
            "  -Can Be Given, 2",
            "     row: Row, needed",
            "     last: boolean, optional",
            "  -Hooks, 1",
            "     useContext, Theme, of react",
            "  -Uses, 2",
            "     Button, as Press, on a condition",
            "     Line, on a condition",
            "  -Used By, 2",
            "     App, for each of several, with row",
            "     Line, on a condition, with row",
        ]
    );
    let keys: std::collections::BTreeSet<_> = model.rows().iter().map(|r| &r.key).collect();
    assert_eq!(keys.len(), model.rows().len());
}
