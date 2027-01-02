use super::*;

fn of(rel: &str, text: &str) -> ComponentFile {
    let declarations = &Vec::new;
    Reader.read(&FileInput {
        rel,
        text,
        declarations,
    })
}

/// `Name?: type = default` of each prop.
fn props(file: &ComponentFile, name: &str) -> Vec<String> {
    let c = file.components.iter().find(|c| c.name == name).unwrap();
    let all = c.shape.props.iter().map(|p| {
        let sign = match p.optional {
            Some(true) => "?",
            Some(false) => "",
            None => "(?)",
        };
        let default = c.defaults.iter().find(|(n, _)| *n == p.name);
        format!(
            "{}{sign}: {}{}",
            p.name,
            p.ty.as_deref().unwrap_or("-"),
            default.map_or(String::new(), |(_, v)| format!(" = {v}"))
        )
    });
    let more = (c.shape.also.iter()).map(|r| format!("+{}", said(r)));
    let unread = c.shape.unread.iter().map(|u| format!("~{u}"));
    all.chain(more).chain(unread).collect()
}

fn said(r: &Reference) -> String {
    let module = r.module.as_ref().map_or(String::new(), |m| format!("{m}:"));
    let part = r.part.as_ref().map_or(String::new(), |p| format!(".{p}"));
    format!("{module}{}{part}", r.name)
}

/// `By > What when` of each use.
fn uses(file: &ComponentFile) -> Vec<String> {
    let all = file.uses.iter().map(|u| {
        let by = u.by.map_or("(file)", |b| &file.components[b].name);
        let maybe = if u.maybe { "?" } else { "" };
        format!("{by} > {}{maybe} {:?}", said(&u.what), u.when)
    });
    all.collect()
}

fn forms(file: &ComponentFile) -> Vec<String> {
    let all = file.components.iter();
    all.map(|c| format!("{} {}", c.name, c.form)).collect()
}

fn names(all: &[Alias]) -> Vec<String> {
    let one = |a: &Alias| {
        let through = a
            .through
            .as_ref()
            .map_or(String::new(), |t| format!(" by {t}"));
        format!("{} = {}{through}", a.name, said(&a.of))
    };
    all.iter().map(one).collect()
}

#[test]
fn every_way_to_write_a_component_is_found() {
    let f = of(
        "src/All.tsx",
        r#"
import React, { memo, forwardRef, Component } from "react";
import { observer } from "mobx-react-lite";
import styled from "styled-components";
function Plain() { return <p/>; }
const Arrow = () => <p/>;
const Kept = memo(function Inner({ a }: { a: number }) { return <p>{a}</p>; });
const Ref = forwardRef<HTMLInputElement, FieldProps>((props, ref) => <input ref={ref} {...props}/>);
const Both = memo(forwardRef<X, Y>((p, r) => <i/>));
export const Watched = observer(() => <b/>);
const Made = () => React.createElement(Plain, { a: 1 });
class Old extends Component<OldProps> { render() { return <Plain/>; } }
class NotOne extends Thing { render() { return 1; } }
const Box = styled.div`color: red;`;
const Rows = items.map(() => <li/>);
const helper = () => <p/>;
function Number2() { return 1; }
"#,
    );
    assert_eq!(
        forms(&f),
        [
            "Plain function",
            "Arrow function",
            "Kept memo",
            "Ref forwardRef",
            "Both memo, forwardRef",
            "Watched observer",
            "Made function",
            "Old class",
            "Box styled"
        ]
    );
    assert_eq!(props(&f, "Ref"), ["+FieldProps"]);
    assert_eq!(props(&f, "Both"), ["+Y"]);
    assert_eq!(props(&f, "Old"), ["+OldProps"]);
    assert_eq!(props(&f, "Kept"), ["a: number"]);
    assert_eq!(uses(&f), ["Made > Plain Plain", "Old > Plain Plain"]);
}

#[test]
fn props_are_read_from_types_patterns_and_use() {
    let f = of(
        "src/Props.tsx",
        r#"
import type { Shared } from "./shared";
interface Base extends Shared { id: string }
type Props = Base & { size?: "s" | "l"; onPick(id: string): void; "aria-label"?: string } & Omit<Other, "x">;
export function Card({ size = "s", id, ...rest }: Props) { return <p/>; }
export const Typed: React.FC<{ on: boolean }> = ({ on = true }) => <p/>;
export function Inline({ a, b }: React.PropsWithChildren<{ a?: number; b: string }>) { return <p/>; }
export function Loose(props) { return <p>{props.title}{props.title}{props.items.length}</p>; }
export function Pattern({ a, b = 2, c: other, ...more }) { return <p/>; }
export function None() { return <p/>; }
function Checked(props) { return <p>{props.x}</p>; }
Checked.propTypes = { x: PropTypes.string.isRequired, y: PropTypes.number };
Checked.defaultProps = { y: 3 };
"#,
    );
    assert_eq!(props(&f, "Card"), ["+Props"]);
    let shape = |n: &str| &f.shapes.iter().find(|s| s.name == n).unwrap().shape;
    let base = shape("Base");
    assert_eq!(
        (base.props.len(), said(&base.also[0]).as_str()),
        (1, "./shared:Shared")
    );
    let own = shape("Props");
    let names: Vec<_> = own
        .props
        .iter()
        .map(|p| (p.name.as_str(), p.optional))
        .collect();
    assert_eq!(
        names,
        [
            ("size", Some(true)),
            ("onPick", Some(false)),
            ("aria-label", Some(true))
        ]
    );
    assert_eq!(own.unread, ["Omit<Other, \"x\">"]);
    assert_eq!(said(&own.also[0]), "Base");
    let card = &f.components[0];
    assert_eq!(card.props_type.as_deref(), Some("Props"));
    assert_eq!(card.defaults, [("size".to_owned(), "\"s\"".to_owned())]);

    assert_eq!(props(&f, "Typed"), ["on: boolean = true"]);
    assert_eq!(
        props(&f, "Inline"),
        ["a?: number", "b: string", "children?: ReactNode"]
    );
    assert_eq!(props(&f, "Loose"), ["title(?): -", "items(?): -"]);
    assert_eq!(
        props(&f, "Pattern"),
        ["a(?): -", "b?: - = 2", "c(?): -", "~...more"]
    );
    assert!(props(&f, "None").is_empty());
    assert_eq!(
        props(&f, "Checked"),
        ["x: PropTypes.string", "y?: PropTypes.number = 3"]
    );
}

#[test]
fn uses_say_who_when_and_with_what() {
    let f = of(
        "src/App.jsx",
        r#"
import React, { Fragment, Suspense, lazy } from "react";
import Nav, { Menu as Top } from "./nav";
import * as UI from "@acme/ui";
import { createRoot } from "react-dom/client";
const Later = lazy(() => import("./Later"));
const Picked = lazy(() => import("./many").then(m => ({ default: m.Picked })));
const Tag = wide ? Nav : Top;
function App({ user, rows, ...rest }) {
  const row = (r) => <UI.Row key={r.id} />;
  if (!user) return <Login />;
  return <Fragment><>
    <Nav open title="x" {...rest}/>
    {user && <Top.Item />}
    {user.a ? <A/> : <B/>}
    {rows.map(r => <Line key={r} icon={<Dot/>} />)}
    <Suspense fallback={<Wait/>}><Later/></Suspense>
    <List as={Line} render={Mode}/>
    <Tag/>
  </></Fragment>;
}
createRoot(document.body).render(<React.StrictMode><App/></React.StrictMode>);
"#,
    );
    assert_eq!(
        uses(&f),
        [
            "App > @acme/ui:Row Plain",
            "App > Login Conditional",
            "App > ./nav:default Plain",
            "App > ./nav:Menu.Item Conditional",
            "App > A Conditional",
            "App > B Conditional",
            "App > Line Repeated",
            "App > Dot Handed",
            "App > react:Suspense Plain",
            "App > Wait Handed",
            "App > Later Plain",
            "App > Line? Handed",
            "App > Mode? Handed",
            "App > List Plain",
            "App > Tag Plain",
            "(file) > App Plain",
        ]
    );
    let nav = &f.uses[2];
    assert_eq!(
        (nav.given.join(" ").as_str(), nav.spreads),
        ("open title", true)
    );
    assert_eq!((nav.written.as_str(), nav.at.line), ("Nav", 12));
    assert_eq!(
        names(&f.locals),
        [
            "Later = ./Later:default by lazy",
            "Picked = ./many:Picked by lazy",
            "Tag = ",
        ]
    );
}

#[test]
fn what_is_given_and_what_shows_nothing_is_understood() {
    let f = of(
        "src/Given.tsx",
        r#"
export function Frame({ container: Box = Plain, Icon, menu: Menu = a ? B : C, children }) {
  const { Outlet } = useRouter();
  return <Box><Icon/><Menu/><Outlet/></Box>;
}
const Quiet = () => null;
function Passes({ children }) { useSize(); return children; }
const Render = ({ render }) => render();
const Unused = ({ render }) => render();
export const x = <Render/>;
"#,
    );
    assert_eq!(
        forms(&f),
        [
            "Frame function",
            "Quiet function",
            "Passes function",
            "Render function"
        ]
    );
    let locals = names(&f.locals);
    let of = |name: &str| {
        let begin = format!("{name} = ");
        locals.iter().find(|l| l.starts_with(&begin)).unwrap()[begin.len()..].to_owned()
    };
    assert_eq!(of("Box"), "Plain by a prop that has it as its default");
    assert_eq!([of("Icon"), of("Menu"), of("Outlet")], ["", "", ""]);
}

#[test]
fn hooks_contexts_and_providers_are_found() {
    let f = of(
        "src/Theme.tsx",
        r#"
import * as React from "react";
import { createContext, useContext, use } from "react";
import { Session } from "./session";
import { useOrders } from "./orders";
export const Theme = createContext("light");
export function Page() {
  const theme = useContext(Theme);
  const [a, setA] = React.useState(0);
  const user = use(Session);
  const orders = useOrders(user);
  const load = use(promise);
  used(); userName();
  return <Theme.Provider value="dark"><Theme value="x"/></Theme.Provider>;
}
export function useSize() { return React.useState(1); }
"#,
    );
    let hooks: Vec<String> = f
        .hooks
        .iter()
        .map(|h| {
            let about = h
                .about
                .as_ref()
                .map_or(String::new(), |a| format!(" {}", said(a)));
            format!(
                "{}{about} from {}",
                h.name,
                h.from.as_ref().map_or("-".into(), said)
            )
        })
        .collect();
    assert_eq!(
        hooks,
        [
            "useContext Theme from react:useContext",
            "useState from react:useState",
            "use ./session:Session from react:use",
            "useOrders from ./orders:useOrders",
            "use from react:use",
        ]
    );
    assert_eq!(f.contexts.len(), 1);
    assert_eq!(
        uses(&f),
        ["Page > Theme.Provider Plain", "Page > Theme Plain"]
    );
}

#[test]
fn what_others_can_ask_for_is_known() {
    let f = of(
        "src/ui/index.ts",
        r#"
import { Card } from "./Card";
export { Button, Link as Anchor } from "./Button";
export { default } from "./Main";
export { Card };
export * from "./forms";
export * as Icons from "./icons";
export type { ButtonProps } from "./Button";
"#,
    );
    assert_eq!(
        names(&f.exports),
        [
            "Button = ./Button:Button",
            "Anchor = ./Button:Link",
            "default = ./Main:default",
            "Card = ./Card:Card",
            "Icons = ./icons:*",
            "ButtonProps = ./Button:ButtonProps",
        ]
    );
    assert_eq!(f.stars, ["./forms"]);

    let f = of(
        "src/orders/index.tsx",
        "export const A = () => <p/>, b = 1;\nexport default function () { return <A/>; }",
    );
    assert_eq!(names(&f.exports), ["A = A", "b = b", "default = orders"]);
    assert_eq!(forms(&f), ["A function", "orders function"]);
    assert_eq!(uses(&f), ["orders > A Plain"]);

    let f = of(
        "src/Orders.jsx",
        "import x from 'x';\nclass Orders extends React.Component { render() { return <p>{this.props.id}</p>; } }\nexport default connect(state => ({}))(withRouter(Orders));",
    );
    assert_eq!(names(&f.exports), ["default = Orders by connect"]);
    assert_eq!(props(&f, "Orders"), ["id(?): -"]);
}

#[test]
fn stories_routes_and_settings_are_read() {
    let f = of(
        "src/Button.stories.tsx",
        r#"
import type { Meta, StoryObj } from "@storybook/react";
import { Button } from "./Button";
const meta = { title: "Button", component: Button } satisfies Meta<typeof Button>;
export default meta;
export const Primary: StoryObj<typeof meta> = { args: { label: "x" } };
export const Small = () => <Button size="s"/>;
"#,
    );
    assert!(f.trial);
    let stories: Vec<String> = f
        .stories
        .iter()
        .map(|s| format!("{} {}", s.name, said(&s.of)))
        .collect();
    assert_eq!(
        stories,
        ["Primary ./Button:Button", "Small ./Button:Button"]
    );

    let f = of(
        "src/routes.tsx",
        r#"
import Home from "./Home";
export const routes = [{ path: "/", element: <Home/>, children: [{ path: "a", lazy: () => import("./A") }] }];
const Tree = () => <Route path="x" element={<Home/>}><Route path="y" Component={Home}/></Route>;
"#,
    );
    let routes: Vec<String> = f
        .routes
        .iter()
        .map(|r| format!("{} {}", r.path, said(&r.of)))
        .collect();
    assert_eq!(
        routes,
        [
            "/x ./Home:default",
            "/x/y ./Home:default",
            "/ ./Home:default",
            "/a ./A:Component"
        ]
    );

    let n = Reader.module_names(
        "tsconfig.json",
        "{ // why\n \"extends\": \"./base.json\", \"compilerOptions\": { \"baseUrl\": \".\", \"paths\": { \"@/*\": [\"./src/*\",], } } }",
    );
    assert_eq!(n.paths, [("@/*".to_owned(), vec!["./src/*".to_owned()])]);
    assert_eq!(
        (n.base.as_deref(), n.extends.as_deref()),
        (Some("."), Some("./base.json"))
    );
    let n = Reader.module_names(
        "package.json",
        r#"{"name":"@acme/ui","main":"dist/x.js","exports":{".":{"source":"./src/main.ts"},"./x":"./x.js"}}"#,
    );
    let (name, files) = n.package.unwrap();
    assert_eq!(
        (name.as_str(), files[0].as_str()),
        ("@acme/ui", "./src/main.ts")
    );
}

#[test]
fn broken_and_deep_source_is_survived() {
    let f = of(
        "src/Broken.tsx",
        "export function A() { return <p>; }\nfunction B( { return <A/>",
    );
    assert!(!f.gaps.is_empty());
    let deep = format!(
        "const A = () => {}<p/>{};",
        "<b>".repeat(20_000),
        "</b>".repeat(20_000)
    );
    of("src/Deep.tsx", &deep);
    let many: String = (0..5_000)
        .map(|n| format!("const C{n} = () => <C0/>;\n"))
        .collect();
    let f = of("src/Many.tsx", &many);
    assert_eq!(
        (f.components.len(), f.uses.len()),
        (MAX_PER_FILE, MAX_PER_FILE)
    );
    assert!(
        f.uses
            .iter()
            .all(|u| u.by.is_none_or(|b| b < f.components.len()))
    );
    assert_eq!(f.gaps.len(), 1);
}
