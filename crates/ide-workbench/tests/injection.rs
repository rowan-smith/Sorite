//! What the Dependency Injection window lists of a real .NET project, as
//! the core read it (P4E-061). No window.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::frameworks::ReportState;
use ide_core::injection::{Shown, Wired};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::injection::{Go, InjectionModel, PROBLEMS, place_of, summary};

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddSingleton<ICache, Cache>();
builder.Services.AddScoped<IOrders, Orders>();
builder.Services.AddKeyedScoped<IMail, Smtp>("smtp");
builder.Services.AddKeyedScoped<IMail, Post>("post");
"#;
const TYPES: &str = r#"public interface IOrders { }
public interface ICache { }
public interface IMail { }
public class Orders(ICache cache, [FromKeyedServices("post")] IMail mail, ILogger<Orders> log) : IOrders { }
public class Cache(IOrders orders) : ICache { }
public class Smtp : IMail { }
public class Post : IMail { }
public class OrdersController(IOrders orders) : ControllerBase { }
"#;

fn write(root: &Path, rel: &str, text: &str) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join(rel), text).unwrap();
}

fn read(root: &Path, config: &Path) -> Arc<Wired> {
    write(
        root,
        "Shop.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>",
    );
    write(root, "Program.cs", PROGRAM);
    write(root, "Types.cs", TYPES);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.set_extension_enabled("sorite.injection", true).unwrap();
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
    wait(&mut ide, &|ide| !ide.injection_projects().is_empty());
    let (project, name) = ide.injection_projects().remove(0);
    assert!(name.contains("shop"), "{name}");
    ide.request_framework_facts(&project).unwrap();
    wait(&mut ide, &|ide| {
        ide.framework_report()
            .is_some_and(|r| r.state == ReportState::Done)
    });
    Arc::clone(ide.injection().unwrap())
}

/// The rows as text, two spaces for each level.
fn lines(m: &InjectionModel) -> Vec<String> {
    (m.rows().iter())
        .map(|r| format!("{}{}", "  ".repeat(r.level - 1), r.said()))
        .collect()
}

#[test]
fn what_is_registered_is_listed_by_how_long_it_lives() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    let wired = read(&root, &base.join("config"));
    let mut m = InjectionModel::default();
    m.view(&wired, Some(&root));
    assert_eq!(
        lines(&m),
        [
            "Problems, 2",
            "  Cache is Singleton and holds IOrders, which is Scoped",
            "  Cache, Orders ask for each other",
            "Singleton, 1",
            "  Cache, as ICache, 2 problems",
            "Scoped, 3",
            "  Orders, as IOrders, 1 problem",
            "  Post, as IMail, key post",
            "  Smtp, as IMail, key smtp",
            "Ask and are not registered, 1",
            "  OrdersController",
        ]
    );
    assert_eq!(
        summary(&wired),
        "4 registrations, 5 questions, 2 problems. Read from the source; nothing was run."
    );

    // One of them opened: where it is registered, what it asks for and who
    // asks for it, each with its place.
    let orders = m
        .rows()
        .iter()
        .find(|r| r.text == "Orders")
        .unwrap()
        .clone();
    m.choose(&orders);
    m.toggle(&orders);
    m.view(&wired, Some(&root));
    let inner: Vec<String> = lines(&m)
        .into_iter()
        .filter(|l| l.starts_with("    "))
        .collect();
    assert_eq!(
        inner,
        [
            "    Registered as IOrders, Program.cs:3",
            "    Asks for ICache, Cache",
            "    Asks for IMail, Post, key post",
            "    Asks for ILogger<Orders>, from the framework",
            "    Asked for by Cache, as IOrders",
            "    Asked for by OrdersController, as IOrders",
        ]
    );
    let at = |m: &InjectionModel, text: &str| {
        let row = m.rows().iter().find(|r| r.text == text).unwrap();
        let place = place_of(&wired, &row.go.unwrap()).unwrap();
        let file = place.path.file_name().unwrap().to_string_lossy();
        format!("{file}:{}", place.line + 1)
    };
    assert_eq!(at(&m, "Orders"), "Types.cs:4");
    assert_eq!(at(&m, "Registered as IOrders"), "Program.cs:3");
    assert_eq!(at(&m, "Asked for by OrdersController"), "Types.cs:8");

    // The keyboard: down into it, and up to what a row is under.
    m.step(2);
    let chosen = |m: &InjectionModel| {
        let mut all = m.rows().iter();
        all.find(|r| m.is_chosen(r)).unwrap().text.clone()
    };
    assert_eq!(chosen(&m), "Asks for ICache");
    m.up();
    assert_eq!(chosen(&m), "Orders");
    m.up();
    assert_eq!(chosen(&m), "Scoped");

    m.filter = "POST".into();
    m.view(&wired, Some(&root));
    assert_eq!(lines(&m), ["Scoped, 1", "  Post, as IMail, key post"]);
    m.filter.clear();
    m.problems_only = true;
    m.view(&wired, Some(&root));
    assert!(!m.rows().iter().any(|r| r.text == "Post"));
    assert_eq!(m.rows()[0].text, PROBLEMS);

    // What was asked about in the editor is shown alone and open.
    let item = wired.all.named("Smtp").next().unwrap();
    m.show(Some(Shown {
        name: "Smtp".into(),
        items: vec![item],
    }));
    m.view(&wired, Some(&root));
    assert_eq!(m.about(), Some("Smtp"));
    assert_eq!(
        lines(&m),
        [
            "Scoped, 1",
            "  Smtp, as IMail, key smtp",
            "    Registered as IMail, Program.cs:4, key smtp",
        ]
    );
    assert!(matches!(m.rows()[2].go, Some(Go::Registration(_))));
    m.show(None);
    m.view(&wired, Some(&root));
    assert!(m.rows().len() > 10);
}
