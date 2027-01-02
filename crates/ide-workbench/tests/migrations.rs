//! What the Migrations window shows of a project whose migration and model
//! the real tool wrote (P4E-015). No window, and nothing runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::migrations::EXTENSION;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::code_health::Line;
use ide_workbench::model::migrations::{List, MigrationsModel, Want, about, notes, set_name};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.0" /></ItemGroup>
</Project>
"#;

const DROP: &str = r#"[DbContext(typeof(ShopContext))]
[Migration("20270105101500_Less")]
public class Less : Migration {
  protected override void Up(MigrationBuilder migrationBuilder) {
    migrationBuilder.DropColumn(name: "Price", table: "Teas");
    migrationBuilder.Sql("UPDATE Teas SET Name = ''");
  }
}
"#;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/languages/dotnet/tests/fixtures/migrations")
}

struct Fixture {
    ide: Ide,
    root: PathBuf,
    model: MigrationsModel,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("shop");
        fs::create_dir_all(root.join("Migrations")).unwrap();
        fs::write(root.join("Shop.csproj"), PROJECT).unwrap();
        fs::write(root.join("Migrations").join("Less.cs"), DROP).unwrap();
        for file in fs::read_dir(fixtures()).unwrap() {
            let file = file.unwrap();
            if file.path().is_dir() {
                continue;
            }
            let to = match file.file_name() == "Shop.cs" {
                true => root.join("Shop.cs"),
                false => root.join("Migrations").join(file.file_name()),
            };
            fs::copy(file.path(), to).unwrap();
        }
        let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
        // No tool of this machine.
        options.toolchain_host = Some(ide_core::toolchains::Host::new(
            ide_core::toolchains::Os::current(),
            ide_core::toolchains::Arch::current(),
            Some(base.join("home")),
            Default::default(),
        ));
        let mut ide = Ide::new(options);
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        let mut out = Self {
            ide,
            root,
            model: MigrationsModel::default(),
            _dir: dir,
        };
        out.read();
        out
    }

    fn read(&mut self) {
        self.ide.read_migrations().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while self.ide.reading_migrations() {
            assert!(Instant::now() < end, "it takes too long");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn lines(&mut self) -> Vec<String> {
        self.model.view(&self.ide);
        (self.model.lines().iter())
            .map(|l| format!("{}{} | {}", "  ".repeat(l.level - 1), l.name, l.more))
            .collect()
    }

    fn line(&mut self, name: &str) -> Line {
        self.model.view(&self.ide);
        let found = self.model.lines().iter().find(|l| l.name == name);
        found.unwrap_or_else(|| panic!("no {name}")).clone()
    }
}

#[test]
fn migrations_are_listed_with_what_they_can_do_to_data() {
    let mut f = Fixture::new();
    let found = f.ide.migrations().unwrap().0.clone();
    assert_eq!(set_name(&found, &found.sets[0]), "ShopContext in Shop");
    let about = about(&found.sets[0]);
    assert!(about.contains("its tool is not installed"), "{about}");
    assert!(notes(&found).is_empty());

    let all = f.lines();
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(all[0], "Less | 2027-01-05, 2 steps, removes stored data");
    let less = f.line("Less");
    f.model.toggle(&less);
    let all = f.lines();
    assert_eq!(all[1], "  Remove column Teas.Price | removes stored data");
    assert!(all[2].ends_with("| own statements, not read"), "{}", all[2]);
    assert_eq!(all[3], "  Open it | Less.cs");
    let (path, line) = f.line("Remove column Teas.Price").go.unwrap();
    assert_eq!(path, f.root.join("Migrations").join("Less.cs"));
    assert_eq!(line, 5);

    f.model.filter = "initial".into();
    assert_eq!(f.lines().len(), 1);
}

#[test]
fn the_model_is_listed_with_keys_and_relations() {
    let mut f = Fixture::new();
    f.model.list = List::Model;
    let line = f.line("Order");
    assert_eq!(line.more, "table Orders, 2 properties");
    f.model.toggle(&line);
    let all = f.lines();
    let id = all.iter().find(|l| l.starts_with("  Id |")).unwrap();
    assert!(id.contains("int, key, given by the database"), "{id}");
    let line = f.line("OrderLine");
    f.model.toggle(&line);
    let text = f.lines().join("\n");
    assert!(
        text.contains("Tea | many to one Tea, by TeaId, on delete Cascade"),
        "{text}"
    );
    f.model.filter = "nothing like it".into();
    assert!(f.lines().is_empty());
}

#[test]
fn what_will_run_is_said_again_when_the_question_changes() {
    let mut f = Fixture::new();
    f.model.view(&f.ide);
    let mut ask = f.model.ask(Want::Add);
    ask.follow(&mut f.ide);
    assert_eq!(ask.plan, Err("Give it a name.".into()));
    ask.name = "Prices".into();
    ask.follow(&mut f.ide);
    let why = ask.plan.clone().unwrap_err();
    assert!(why.contains("is not installed. This installs it"), "{why}");

    let tools = f.root.join(".config");
    fs::create_dir_all(&tools).unwrap();
    let text =
        r#"{"version":1,"tools":{"dotnet-ef":{"version":"10.0.0","commands":["dotnet-ef"]}}}"#;
    fs::write(tools.join("dotnet-tools.json"), text).unwrap();
    f.read();
    f.model.view(&f.ide);
    let mut ask = f.model.ask(Want::Script);
    ask.follow(&mut f.ide);
    let first = ask.plan.clone().unwrap();
    assert_eq!(first.label, "SQL of all migrations");
    ask.follow(&mut f.ide);
    assert_eq!(ask.plan.as_ref().unwrap().id, first.id, "nothing changed");
    ask.any_state = true;
    ask.follow(&mut f.ide);
    let second = ask.plan.clone().unwrap();
    assert!(second.commands[1].contains("--idempotent"), "{second:?}");
    assert_eq!(f.ide.migration_plan(), Some(&second));
    // Reading again forgets it, and it is made again.
    f.read();
    ask.follow(&mut f.ide);
    assert_ne!(ask.plan.as_ref().unwrap().id, second.id);

    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    f.model.view(&f.ide);
    assert!(f.model.lines().is_empty());
}

#[test]
fn the_model_is_a_graph_for_the_diagram() {
    use ide_core::architecture_graphs::{EXTENSION as ARCHITECTURE, Question, Scope};
    let mut f = Fixture::new();
    (f.ide.set_extension_enabled(ARCHITECTURE, true)).unwrap();
    let question = Question::new(Scope::Entities(0));
    let end = Instant::now() + Duration::from_secs(60);
    let drawn = loop {
        f.ide.draw_architecture(&question);
        if let Some(drawn) = f.ide.drawn_architecture() {
            break drawn.clone();
        }
        assert!(Instant::now() < end, "it takes too long");
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    };
    let graph = &drawn.source.graph;
    assert!(graph.gaps[0].contains("as the last migration wrote it down"));
    let mut said: Vec<String> = (graph.edges.iter())
        .map(|e| {
            let name = |n: usize| &graph.nodes[n].name;
            format!("{} {} {}", name(e.from), e.relation.label(), name(e.to))
        })
        .collect();
    said.sort();
    assert_eq!(
        said,
        [
            "GreenTea extends Tea",
            "OrderLine many to one Order",
            "OrderLine many to one Tea",
            "Origin#Origin part of Tea",
            "TagTea many to one Tag",
            "TagTea many to one Tea",
        ]
    );
}
