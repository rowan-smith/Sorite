//! P4E-061: dependency injection of a project, read from its source when
//! somebody asks: across the projects of a solution, at the caret, as
//! problems and as a graph, and gone when the extension is off.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::architecture_graphs::{Question, Scope, Standing};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::frameworks::ReportState;
use ide_core::injection::tools::ProblemKind;
use ide_core::injection::{EXTENSION, SHOW, Want, Wired};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState};

const WEB: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><ProjectReference Include="../Domain/Domain.csproj" /></ItemGroup>
</Project>
"#;
const LIBRARY: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#;
const PROGRAM: &str = r#"using Domain;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddScoped<IOrders, Orders>();
builder.Services.AddSingleton<ICache, Cache>();
builder.Services.AddScoped(typeof(IStore<>), typeof(Store<>));
builder.Services.AddScoped<IMail, SmtpMail>();
builder.Services.AddScoped<IMail, TestMail>();
builder.Services.AddScoped<Ring>();
builder.Services.AddScoped<Chain>();
var app = builder.Build();
app.MapGet("/orders", (IOrders orders, int page) => orders.All(page));
app.Run();
"#;
const DOMAIN: &str = r#"namespace Domain;
public interface IOrders { }
public interface ICache { }
public interface IStore<T> { }
public interface IMail { }
public interface IPrices { }
public class Order { }
public class Orders(IStore<Order> store, IPrices prices, ILogger<Orders> log) : IOrders { }
public class Store<T> : IStore<T> { }
public class Cache(IStore<Order> store) : ICache { }
public class SmtpMail : IMail { }
public class TestMail : IMail { }
public class Ring(Chain chain) { }
public class Chain(Ring ring) { }
public class NotRegistered(IOrders orders) { }
"#;
const CONTROLLER: &str = r#"using Domain;
public class OrdersController : ControllerBase
{
    private readonly IOrders _orders;
    public OrdersController(IOrders orders, IMail mail) { _orders = orders; }
}
"#;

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
    ide.set_extension_enabled("sorite.injection", true).unwrap();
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

fn shop() -> Fixture {
    fixture(&[
        (
            "Shop.slnx",
            "<Solution>\n  <Project Path=\"Web/Web.csproj\" />\n  <Project Path=\"Domain/Domain.csproj\" />\n</Solution>\n",
        ),
        ("Web/Web.csproj", WEB),
        ("Web/Program.cs", PROGRAM),
        ("Web/OrdersController.cs", CONTROLLER),
        ("Domain/Domain.csproj", LIBRARY),
        ("Domain/Domain.cs", DOMAIN),
    ])
}

impl Fixture {
    fn read(&mut self, file: &str) -> Wired {
        let id = self
            .ide
            .framework_project_of(&self.root.join(file))
            .unwrap();
        self.ide.request_framework_facts(&id).unwrap();
        wait(&mut self.ide, "the scan", |ide, _| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
        self.ide.injection().unwrap().as_ref().clone()
    }

    fn open(&mut self, file: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(file)).unwrap()
    }

    fn put_caret(&mut self, doc: DocumentId, text: &str) {
        let all = self.ide.document(doc).unwrap().text.text();
        let caret = all[..all.find(text).unwrap()].chars().count();
        self.ide.set_selection(doc, Selection::caret(caret));
    }

    /// Ask at `text` of a file, and what came of it: a place that is gone
    /// to as file and line, a notice, or what the window shows.
    fn ask(&mut self, doc: DocumentId, text: &str, want: Want) -> String {
        self.put_caret(doc, text);
        let mut events = self.ide.ask_injection(doc, want).unwrap();
        let mut told = None;
        wait(
            &mut self.ide,
            &format!("the answer to {text}"),
            |ide, new| {
                events.extend(new.iter().cloned());
                for e in events.drain(..) {
                    match e {
                        IdeEvent::Navigate(doc) => {
                            let d = ide.document(doc).unwrap();
                            let name = d.path.file_name().unwrap().to_string_lossy();
                            let line = d.text.char_to_utf16(d.selection.head).line;
                            told = Some(format!("{name}:{line}"));
                        }
                        IdeEvent::Notice(why) => told = Some(why.text().to_owned()),
                        _ => {}
                    }
                }
                if let Some(shown) = ide.take_injection_shown() {
                    told = Some(format!("{} x{}", shown.name, shown.items.len()));
                }
                told.is_some()
            },
        );
        told.unwrap()
    }
}

fn answers(w: &Wired, consumer: &str, service: &str) -> Vec<String> {
    let asks = w.all.asks.iter().enumerate();
    let mut of = asks.filter(|(_, a)| {
        w.all.items[a.item].name == consumer && a.asked.service.starts_with(service)
    });
    let (n, _) = of.next().unwrap_or_else(|| panic!("{consumer} {service}"));
    let items = w.all.answered_by(n).into_iter();
    items.map(|i| w.all.items[i].name.clone()).collect()
}

#[test]
fn a_program_registers_the_classes_of_its_library() {
    let mut f = shop();
    let w = f.read("Web/Program.cs");
    assert_eq!(answers(&w, "OrdersController", "IOrders"), ["Orders"]);
    assert_eq!(answers(&w, "OrdersController", "IMail"), ["TestMail"]);
    assert_eq!(answers(&w, "GET /orders", "IOrders"), ["Orders"]);
    assert_eq!(answers(&w, "Orders", "IStore"), ["Store"]);
    assert!(
        w.all.named("NotRegistered").next().is_none(),
        "a class that nobody registers asks the framework for nothing"
    );
    // Each stands where it is declared, in the other project.
    let orders = w.all.named("Orders").next().unwrap();
    let place = w.place_of(orders).unwrap();
    assert!(place.path.ends_with("Domain/Domain.cs") && place.line == 7);
    let problems: Vec<(ProblemKind, &str)> = (w.all.problems.iter())
        .map(|p| (p.kind, p.message.as_str()))
        .collect();
    assert_eq!(
        problems,
        [
            (
                ProblemKind::Missing,
                "Orders asks for IPrices, and no registration of it was found"
            ),
            (
                ProblemKind::HeldTooLong,
                "Cache is Singleton and holds IStore<Order>, which is Scoped"
            ),
            (ProblemKind::Cycle, "Ring, Chain ask for each other"),
        ]
    );
    // The same are in the list of problems.
    let listed = f.ide.problems();
    let file = (listed.iter())
        .find(|p| p.path.ends_with("Domain/Domain.cs"))
        .unwrap();
    let codes: Vec<&str> = (file.problems.iter())
        .filter(|p| p.source.as_deref() == Some("injection"))
        .filter_map(|p| p.code.as_deref())
        .collect();
    assert_eq!(codes, ["missing", "held-too-long", "cycle"]);
}

#[test]
fn a_name_at_the_caret_leads_to_its_registration_and_to_who_asks() {
    let mut f = shop();
    let doc = f.open("Web/OrdersController.cs");
    // Reads the project first: nobody asked before.
    assert!(f.ide.framework_report().is_none());
    let at = |f: &mut Fixture, doc, text| f.ask(doc, text, Want::Registration);
    assert_eq!(at(&mut f, doc, "orders, IMail"), "Program.cs:3");
    // Two registrations of one service: what the question gets is known.
    assert_eq!(at(&mut f, doc, "IMail mail"), "Program.cs:7");
    let domain = f.open("Domain/Domain.cs");
    assert_eq!(at(&mut f, domain, "IMail { }"), "IMail x2");
    assert_eq!(
        at(&mut f, domain, "IPrices { }"),
        "No registration of IPrices was found."
    );
    assert_eq!(
        at(&mut f, domain, "namespace"),
        "No registration of namespace was found."
    );

    f.put_caret(domain, "IOrders { }");
    f.ide.ask_injection(domain, Want::Consumers).unwrap();
    let shown = f.ide.take_injection_shown().unwrap();
    let w = f.ide.injection().unwrap();
    let asked_by: Vec<&str> = (w.all.items[shown.items[0]].asked_by.iter())
        .map(|n| w.all.items[w.all.asks[*n].item].name.as_str())
        .collect();
    assert_eq!(asked_by, ["OrdersController", "GET /orders"]);
}

#[test]
fn a_changed_file_is_read_again_and_what_was_read_says_that_it_is_old() {
    let mut f = shop();
    f.read("Web/Program.cs");
    let program = f.open("Web/Program.cs");
    assert!(!f.ide.injection_outdated());
    f.put_caret(program, "var app");
    let more = "builder.Services.AddScoped<IPrices, Prices>();\n";
    f.ide.edit(program, EditCommand::Insert(more.into()));
    assert!(f.ide.injection_outdated());
    let domain = f.open("Domain/Domain.cs");
    let to = f.ask(domain, "IPrices { }", Want::Registration);
    assert_eq!(to, "Program.cs:10");
    let w = f.ide.injection().unwrap();
    assert_eq!(answers(w, "Orders", "IPrices"), ["Prices"]);
    assert!(!f.ide.injection_outdated());
}

#[test]
fn it_is_drawn_as_a_graph() {
    let mut f = shop();
    let question = Question::new(Scope::Injection);
    f.ide.draw_architecture(&question);
    assert!(matches!(
        f.ide.architecture_standing(),
        Standing::Nothing(why) if why.contains("No injection was read")
    ));
    f.read("Web/Program.cs");
    wait(&mut f.ide, "the graph", |ide, _| {
        ide.draw_architecture(&question);
        ide.drawn_architecture().is_some()
    });
    let drawn = f.ide.drawn_architecture().cloned().unwrap();
    let graph = &drawn.source.graph;
    graph.check().unwrap();
    let find = |name: &str| graph.nodes.iter().position(|n| n.name == name).unwrap();
    let (who, orders) = (find("OrdersController"), find("Orders"));
    assert_eq!(graph.nodes[orders].group.as_deref(), Some("Scoped"));
    assert_eq!(drawn.source.cycles.len(), 1);
    let controller = f.open("Web/OrdersController.cs");
    let events = f.ide.open_architecture_relation(who, orders);
    assert!(events.contains(&IdeEvent::Navigate(controller)));
}

#[test]
fn nothing_is_left_when_it_is_off() {
    let mut f = shop();
    let w = f.read("Web/Program.cs");
    assert!(!w.all.items.is_empty());
    assert!(f.ide.commands().iter().any(|c| c.id == SHOW));
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.injection().is_none());
    assert!(!f.ide.commands().iter().any(|c| c.id == SHOW));
    assert!(f.ide.problems().is_empty());
    let doc = f.open("Web/Program.cs");
    assert!(f.ide.ask_injection(doc, Want::Registration).is_err());
    // The facts of the frameworks are still read.
    let id = f.ide.framework_report().unwrap().project.clone();
    f.ide.request_framework_facts(&id).unwrap();
    wait(&mut f.ide, "the scan", |ide, _| {
        ide.framework_report()
            .is_some_and(|r| r.state != ReportState::Running)
    });
    let report = f.ide.framework_report().unwrap();
    assert!(!report.facts.is_empty() && report.injection.is_none());
}

#[test]
fn functions_of_the_same_name_in_two_files_are_two() {
    let route = |name: &str| {
        format!(
            "from fastapi import APIRouter, Depends\nfrom .db import get_db\nrouter = APIRouter()\ndef current(db = Depends(get_db)): return 1\n@router.get(\"/{name}\")\ndef {name}(one = Depends(current)): return one\n"
        )
    };
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1\"\ndependencies = [\"fastapi==0.168.4\"]\n",
        ),
        ("shop/__init__.py", ""),
        ("shop/db.py", "def get_db(): yield 1\n"),
        ("shop/a.py", &route("users")),
        ("shop/b.py", &route("items")),
    ]);
    let w = f.read("shop/a.py");
    assert_eq!(w.all.named("current").count(), 2);
    let db = w.all.named("get_db").next().unwrap();
    assert_eq!(w.all.items[db].asked_by.len(), 2);
    assert!(w.place_of(db).unwrap().path.ends_with("shop/db.py"));
    assert!(w.all.problems.is_empty());
}

/// How long a large program takes, with and without the extension.
#[test]
#[ignore = "measures; run it alone in an optimised build"]
fn a_large_program_is_read() {
    const SERVICES: usize = 2000;
    let mut program = String::from("var builder = WebApplication.CreateBuilder(args);\n");
    let mut files = vec![("Big.csproj".to_owned(), WEB.to_owned())];
    for n in 0..SERVICES {
        program += &format!("builder.Services.AddScoped<IService{n}, Service{n}>();\n");
        let asks: Vec<String> = (1..=5)
            .map(|d| n + d * 7)
            .filter(|m| *m < SERVICES)
            .map(|m| format!("IService{m} s{m}"))
            .collect();
        files.push((
            format!("Part{}/Service{n}.cs", n % 40),
            format!(
                "namespace Big;\npublic interface IService{n} {{ }}\npublic class Service{n}({}) : IService{n}\n{{\n{}}}\n",
                asks.join(", "),
                "    public int Add(int a, int b) { return a + b; }\n".repeat(60)
            ),
        ));
    }
    files.push(("Program.cs".into(), program));
    let files: Vec<(&str, &str)> = (files.iter())
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut f = fixture(&files);
    let id = (f.ide)
        .framework_project_of(&f.root.join("Program.cs"))
        .unwrap();
    for on in [true, false, true, false, true, false] {
        f.ide.set_extension_enabled(EXTENSION, on).unwrap();
        let start = Instant::now();
        f.ide.request_framework_facts(&id).unwrap();
        wait(&mut f.ide, "the scan", |ide, _| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
        let all = f.ide.injection().map(|w| {
            let a = &w.all;
            (a.items.len(), a.asks.len(), a.problems.len())
        });
        println!("on {on}: {:?}, {all:?}", start.elapsed());
    }
}
