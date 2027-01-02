//! P4E-031: the components of a project as its source says them: across
//! files, other names, settings and packages, at the caret and as a graph,
//! and gone when the extension is off.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::architecture_graphs::{Question, Scope, Standing};
use ide_core::components::contract::When;
use ide_core::components::{By, Known, REACT as EXTENSION, SHOW, What};
use ide_core::config::ConfigPaths;
use ide_core::frameworks::ReportState;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut events = Vec::new();
    loop {
        events.extend(ide.poll(Instant::now()));
        if done(ide, &events) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        events = ide.wait_for_background(Duration::from_millis(20));
    }
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    for (rel, text) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch.native = false;
    let mut ide = Ide::new(options);
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide, _| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

const SHOP: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{"name":"shop","workspaces":["packages/*"],"dependencies":{"react":"^19.0.0","react-router":"^7.0.0","@acme/ui":"workspace:*"}}"#,
    ),
    (
        "tsconfig.json",
        "{ \"extends\": \"./tsconfig.base.json\", // the names are there\n }",
    ),
    (
        "tsconfig.base.json",
        r#"{"compilerOptions":{"baseUrl":"./src","paths":{"@/*":["./*"]}}}"#,
    ),
    (
        "packages/ui/package.json",
        r#"{"name":"@acme/ui","main":"dist/index.js","peerDependencies":{"react":"^19.0.0"}}"#,
    ),
    (
        "packages/ui/src/index.ts",
        "export * from './Button';\nexport { default as Card } from './Card';\n",
    ),
    (
        "packages/ui/src/Button.tsx",
        r#"import type { Size } from "./sizes";
export interface ButtonProps extends Size { label: string; onPress?(): void }
export const Button = ({ label, size = "m" }: ButtonProps) => <button>{label}</button>;
"#,
    ),
    (
        "packages/ui/src/sizes.ts",
        "export type Size = { size?: 's' | 'm' };\nexport type Loop = Loop & { a: 1 };\n",
    ),
    (
        "packages/ui/src/Card.jsx",
        "import { connect } from 'react-redux';\nfunction Inner(props) { return <p>{props.title}</p>; }\nexport default connect(s => s)(Inner);\n",
    ),
    (
        "src/main.tsx",
        "import { createRoot } from 'react-dom/client';\nimport App from './App';\ncreateRoot(document.body).render(<App />);\n",
    ),
    (
        "src/theme.ts",
        "import { createContext } from 'react';\nexport const Theme = createContext('light');\n",
    ),
    (
        "src/App.tsx",
        r#"import { lazy, Suspense } from "react";
import { Routes, Route } from "react-router";
import * as UI from "@acme/ui";
import { Theme } from "@/theme";
import Orders from "pages/Orders";
const Help = lazy(() => import("./pages/Help"));
export default function App({ items }: { items: string[] }) {
  return (
    <Theme.Provider value="dark">
      {items.map(i => <UI.Button key={i} label={i} />)}
      {items.length ? <UI.Card title="x" /> : <Missing />}
      <Routes>
        <Route path="/orders" element={<Orders />} />
        <Route path="/help" element={<Help />} />
      </Routes>
    </Theme.Provider>
  );
}
"#,
    ),
    (
        "src/pages/Orders.tsx",
        r#"import { useContext } from "react";
import { Theme } from "../theme";
import { Button } from "@acme/ui";
export default function Orders() {
  const theme = useContext(Theme);
  return <Button label={theme} {...more} />;
}
"#,
    ),
    (
        "src/pages/Help.tsx",
        "export default function Help() { return <p/>; }\nexport const Unused = () => <Help/>;\n",
    ),
    (
        "src/Button.stories.tsx",
        "import { Button } from '@acme/ui';\nexport default { component: Button };\nexport const Plain = () => <Button label=\"a\"/>;\n",
    ),
];

impl Fixture {
    fn read(&mut self) {
        let project = self.ide.component_projects()[0].0.clone();
        self.ide.request_framework_facts(&project).unwrap();
        wait(&mut self.ide, "the scan", |ide, _| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
    }

    fn known(&self) -> &Known {
        self.ide.components().unwrap()
    }
}

/// `By > What` with when and through what, of every use.
fn uses(known: &Known) -> Vec<String> {
    let all = &known.all;
    let one = |u: &ide_core::components::Used| {
        let by = match u.by {
            By::Item(i) => all.items[i].name.clone(),
            By::File(f) => all.files[f].clone(),
        };
        let what = match &u.what {
            What::Item(i) => all.items[*i].name.clone(),
            What::Context(c) => format!("[{}]", all.contexts[*c].name),
            What::Package { package, name } => format!("{package}:{name}"),
            What::Unknown(why) => format!("? {why}"),
        };
        let when = match u.when {
            When::Plain => String::new(),
            when => format!(" {when:?}"),
        };
        let through = u.through.join(" ");
        format!("{by} > {what}{when} {through}")
            .trim_end()
            .to_owned()
    };
    all.uses.iter().map(one).collect()
}

#[test]
fn a_name_is_followed_to_its_component() {
    let mut f = fixture(SHOP);
    assert!(f.ide.components().is_none());
    f.read();
    let k = f.known();
    assert_eq!(
        uses(k),
        [
            "App > [Theme]",
            "App > Button Repeated",
            "App > Inner Conditional connect",
            "App > ? Missing is not declared here as a component that Sorite can read Conditional",
            "App > react-router:Routes",
            "App > react-router:Route",
            "App > Orders Handed",
            "App > react-router:Route",
            "App > Help Handed lazy",
            "Plain > Button",
            "src/main.tsx > App",
            "Unused > Help",
            "Orders > Button",
        ]
    );
    let item = |name: &str| k.all.items.iter().find(|i| i.name == name).unwrap();
    let button = item("Button");
    let props: Vec<_> = (button.props.iter())
        .map(|p| (p.name.as_str(), p.optional, p.default.as_deref()))
        .collect();
    assert_eq!(
        props,
        [
            ("label", Some(false), None),
            ("onPress", Some(true), None),
            ("size", Some(true), Some("\"m\""))
        ]
    );
    let sizes = k.place(button.props_in[2], button.props[2].at, "size");
    assert!(sizes.path.ends_with("sizes.ts"));
    assert!(button.unread.is_empty());
    assert_eq!(button.stories[0].name, "Plain");
    assert_eq!(button.used_by.len(), 3);
    assert_eq!(item("Orders").routes[0].name, "/orders");
    assert_eq!(item("Help").routes[0].name, "/help");
    let hook = &item("Orders").hooks[0];
    assert_eq!(hook.about, Some(What::Context(0)));
    assert_eq!(hook.package.as_deref(), Some("react"));
    let theme = &k.all.contexts[0];
    assert_eq!((theme.given.len(), theme.read_by.len()), (1, 1));
    let first: Vec<&str> = (k.all.first().into_iter())
        .map(|i| k.all.items[i].name.as_str())
        .collect();
    assert_eq!(first, ["App", "Unused"]);
    assert!(k.all.gaps.is_empty(), "{:?}", k.all.gaps);
}

#[test]
fn the_caret_finds_a_component_and_changes_are_noticed() {
    let mut f = fixture(SHOP);
    let doc = f.ide.open_file(&f.root.join("src/App.tsx")).unwrap();
    let text = f.ide.document(doc).unwrap().text.text();
    // `Card` is another name for what the package connects.
    let at = text.find("UI.Card").unwrap() + 4;
    f.ide.set_selection(doc, Selection::caret(at));
    f.ide.ask_component(doc).unwrap();
    let mut wanted = None;
    wait(&mut f.ide, "the answer", |ide, _| {
        wanted = wanted.take().or_else(|| ide.take_wanted_component());
        wanted.is_some()
    });
    let wanted = wanted.unwrap();
    let k = f.known();
    assert_eq!(wanted.name, "Card");
    assert_eq!(k.all.items[wanted.items[0]].name, "Inner");
    assert!(!f.ide.components_outdated());
    f.ide.set_selection(doc, Selection::caret(0));
    f.ide.edit(
        doc,
        EditCommand::Insert("const New = () => <App/>;\n".into()),
    );
    assert!(f.ide.components_outdated());
    f.read();
    assert!(!f.ide.components_outdated());
    assert!(f.known().all.items.iter().any(|i| i.name == "New"));
}

/// Stories and entry files beside `src` belong to the project, packages and
/// what a build made do not.
#[test]
fn what_lies_beside_the_source_folder_is_read() {
    let mut f = fixture(&[
        ("package.json", r#"{"dependencies":{"react":"19"}}"#),
        ("src/App.jsx", "export const App = () => <p/>;"),
        (
            "main.jsx",
            "import { App } from './src/App';\nrender(<App/>);",
        ),
        (
            "stories/App.stories.jsx",
            "import { App } from '../src/App';\nexport default { component: App };\nexport const One = {};",
        ),
        ("node_modules/x/X.jsx", "export const X = () => <p/>;"),
        ("dist/Y.jsx", "export const Y = () => <p/>;"),
    ]);
    f.read();
    let known = f.known();
    let files: Vec<&str> = known.all.files.iter().map(|f| f.as_ref()).collect();
    assert_eq!(
        files,
        ["main.jsx", "src/App.jsx", "stories/App.stories.jsx"]
    );
    assert_eq!(known.all.items[0].stories.len(), 1);
    let of = |name: &str| f.ide.component_project_of(&f.root.join(name));
    assert!(of("main.jsx").is_some());
    assert_eq!(of("main.jsx"), of("src/App.jsx"));
}

/// One file that gives on what many others have: none of them is too many.
#[test]
fn a_name_is_found_among_many_modules() {
    let all: String = (0..200)
        .map(|n| format!("export * from './m{n}';\n"))
        .collect();
    let mut f = fixture(&[
        ("package.json", r#"{"dependencies":{"react":"19"}}"#),
        ("index.ts", &all),
        ("m7.ts", "export * from '.';"),
        ("m199.tsx", "export const Last = () => <p/>;"),
        ("main.tsx", "import { Last } from '.';\nrender(<Last/>);"),
    ]);
    f.read();
    assert_eq!(uses(f.known()), ["main.tsx > Last"]);
}

#[test]
fn circles_and_what_is_not_there_end() {
    let mut f = fixture(&[
        ("package.json", r#"{"dependencies":{"react":"19"}}"#),
        ("a.ts", "export * from './b';\nexport { X } from './b';"),
        ("b.ts", "export * from './a';\nexport { X } from './a';"),
        ("../outside.tsx", "export const Out = () => <p/>;"),
        (
            "c.tsx",
            "import { X, Y } from './a';\nimport { Out } from '../outside';\nimport icon from './x.svg';\ntype P = P & Q; type Q = { q: 1 } & P;\nexport const C = (p: P) => <><X/><Y/><Out/><C/></>;",
        ),
    ]);
    f.read();
    let k = f.known();
    let uses = uses(k);
    assert!(uses[..3].iter().all(|u| u.starts_with("C > ?")), "{uses:?}");
    assert_eq!(uses[3], "C > C");
    assert_eq!(k.all.items.len(), 1);
    assert_eq!(k.all.items[0].props.len(), 1);
}

#[test]
fn it_is_a_graph_and_goes_with_the_extension() {
    let mut f = fixture(SHOP);
    f.ide
        .set_extension_enabled("sorite.architecture", true)
        .unwrap();
    let question = Question::new(Scope::Components);
    f.ide.draw_architecture(&question);
    assert!(matches!(
        f.ide.architecture_standing(),
        Standing::Nothing(why) if why.contains("Show Components")
    ));
    f.read();
    wait(&mut f.ide, "the graph", |ide, _| {
        ide.draw_architecture(&question);
        ide.drawn_architecture().is_some()
    });
    let graph = &f.ide.drawn_architecture().unwrap().source.graph;
    // Without the story.
    assert_eq!((graph.nodes.len(), graph.edges.len()), (6, 6));
    assert!(graph.gaps[0].contains("what the source says"));

    assert!(f.ide.commands().iter().any(|c| c.id == SHOW));
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!f.ide.components_on() && f.ide.components().is_none());
    assert!(!f.ide.commands().iter().any(|c| c.id == SHOW));
    assert!(f.ide.component_projects().is_empty());
    // The framework's facts are as they are without it.
    let project = (f.ide.framework_project_of(&f.root.join("src/App.tsx"))).unwrap();
    f.ide.request_framework_facts(&project).unwrap();
    wait(&mut f.ide, "the scan", |ide, _| {
        ide.framework_report()
            .is_some_and(|r| r.state != ReportState::Running)
    });
    let report = f.ide.framework_report().unwrap();
    assert!(!report.facts.is_empty() && report.components.is_none());
}
