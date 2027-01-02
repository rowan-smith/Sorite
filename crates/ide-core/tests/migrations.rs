//! P4E-015: what the source of an Entity Framework Core project says, and
//! what its own tool is asked to do. The tool here is a script that answers
//! as `dotnet ef` 10 does; the real one runs in the ignored test at
//! the end, which CI runs with the .NET 10 SDK.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::migrations::contract::{Operation, Risk};
use ide_core::migrations::{EXTENSION, Found, SHOW, VIEW};
#[cfg(unix)]
use ide_core::migrations::{Ended, PlanView, Ran, contract::Answer};
use ide_core::{Ide, IdeOptions};

fn at(root: &Path, name: &str) -> PathBuf {
    name.split('/').fold(root.to_path_buf(), |p, n| p.join(n))
}

fn write(root: &Path, name: &str, text: &str) {
    let path = at(root, name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

const SOLUTION: &str = r#"<Solution>
  <Project Path="src/App/App.csproj" />
  <Project Path="src/Data/Data.csproj" />
  <Project Path="src/Other/Other.csproj" />
</Solution>
"#;

const APP: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><ProjectReference Include="../Data/Data.csproj" /></ItemGroup>
</Project>
"#;

const DATA: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.0" /></ItemGroup>
</Project>
"#;

const OTHER: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#;

const CONTEXT: &str = "namespace Shop.Data;\npublic class ShopContext : DbContext {\n  public DbSet<Tea> Teas => Set<Tea>();\n}\n";

const SNAPSHOT: &str = r#"namespace Shop.Data.Migrations {
  [DbContext(typeof(ShopContext))]
  partial class ShopContextModelSnapshot : ModelSnapshot {
    protected override void BuildModel(ModelBuilder modelBuilder) {
      modelBuilder.HasAnnotation("ProductVersion", "10.0.0");
      modelBuilder.Entity("Shop.Data.Tea", b => { b.Property<int>("Id"); b.HasKey("Id"); b.ToTable("Teas"); });
    }
  }
}
"#;

fn migration(name: &str, steps: &str) -> String {
    format!(
        "namespace Shop.Data.Migrations {{\n  public partial class {name} : Migration {{\n    protected override void Up(MigrationBuilder migrationBuilder) {{\n      {steps}\n    }}\n    protected override void Down(MigrationBuilder migrationBuilder) {{ }}\n  }}\n}}\n"
    )
}

fn designer(name: &str, id: &str) -> String {
    format!(
        "namespace Shop.Data.Migrations {{\n  [DbContext(typeof(ShopContext))]\n  [Migration(\"{id}\")]\n  partial class {name} {{\n    protected override void BuildTargetModel(ModelBuilder modelBuilder) {{ }}\n  }}\n}}\n"
    )
}

/// Answers as the tool does, and writes down how it was called and where.
#[cfg(unix)]
const TOOL: &str = r#"#!/bin/sh
echo "$PWD|$ASPNETCORE_ENVIRONMENT|$*" >> "$HOME/calls"
case "$*" in
  *Sleepy*) sleep 60 ;;
  restore*) echo "Restored" ;;
  *"migrations add"*)
    echo "info:    Build started..."
    mkdir -p ../Data/Migrations ../Data/bin
    echo "// new" > ../Data/Migrations/20270102000000_$4.cs
    echo "// changed" > ../Data/Migrations/ShopContextModelSnapshot.cs
    echo "no source" > ../Data/log.txt
    echo "// built" > ../Data/bin/Built.cs
    echo "// not of the project" > Other.cs ;;
  *"migrations remove"*)
    rm ../Data/Migrations/20260102000000_Prices.cs ../Data/Migrations/20260102000000_Prices.Designer.cs ;;
  *has-pending*)
    echo "error:   Changes have been made to the model since the last migration. Add a new migration."; exit 1 ;;
  *script*) echo "data:    CREATE TABLE Teas (Id INTEGER);" ;;
  *info*) echo "error:   No database provider. Password=hunter2;"; exit 1 ;;
esac
"#;

struct Fixture {
    ide: Ide,
    root: PathBuf,
    _dir: tempfile::TempDir,
    #[cfg(unix)]
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let (root, home) = (base.join("shop"), base.join("home"));
        write(&root, "Shop.slnx", SOLUTION);
        write(&root, "src/Directory.Build.props", "<Project />\n");
        write(&root, "src/App/App.csproj", APP);
        write(&root, "src/App/Program.cs", "// starts\n");
        write(&root, "src/Data/Data.csproj", DATA);
        write(&root, "src/Data/ShopContext.cs", CONTEXT);
        write(&root, "src/Other/Other.csproj", OTHER);
        let folder = "src/Data/Migrations";
        let first = r#"migrationBuilder.CreateTable(name: "Teas", columns: t => new { });"#;
        let second = r#"migrationBuilder.DropColumn(name: "Price", table: "Teas");"#;
        for (name, id, steps) in [
            ("Prices", "20260102000000_Prices", second),
            ("Initial", "20260101000000_Initial", first),
        ] {
            write(&root, &format!("{folder}/{id}.cs"), &migration(name, steps));
            write(
                &root,
                &format!("{folder}/{id}.Designer.cs"),
                &designer(name, id),
            );
        }
        write(
            &root,
            &format!("{folder}/Draft.cs"),
            &migration("Draft", ""),
        );
        write(
            &root,
            &format!("{folder}/ShopContextModelSnapshot.cs"),
            SNAPSHOT,
        );
        fs::create_dir_all(home.join(".dotnet/tools/.store/dotnet-ef/10.0.1")).unwrap();
        let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
        let mut env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bin = home.join("bin");
            fs::create_dir_all(&bin).unwrap();
            let tool = bin.join("dotnet");
            fs::write(&tool, TOOL.replace("$HOME", &home.display().to_string())).unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
            env.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
        }
        env.insert("HOME".into(), home.display().to_string());
        env.remove("DOTNET_ROOT");
        options.toolchain_host = Some(ide_toolchains::Host::new(
            ide_toolchains::Os::current(),
            ide_toolchains::Arch::current(),
            Some(home.clone()),
            env,
        ));
        let mut ide = Ide::new(options);
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self {
            ide,
            root,
            _dir: dir,
            #[cfg(unix)]
            home,
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.ide.poll(Instant::now());
            if done(&mut self.ide) {
                return;
            }
            assert!(
                Instant::now() < end,
                "no {what}; projects {:?}",
                self.ide.projects()
            );
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn read(&mut self) -> Found {
        self.ide.read_migrations().unwrap();
        self.until("end of reading", |ide| !ide.reading_migrations());
        assert_eq!(self.ide.migrations_failure(), None);
        (**self.ide.migrations().unwrap().0).clone()
    }

    #[cfg(unix)]
    fn plan(&mut self, operation: Operation) -> Result<PlanView, String> {
        let program = self.ide.migrations().unwrap().0.sets[0].programs[0];
        self.ide.plan_migration(0, program, None, operation)
    }

    #[cfg(unix)]
    fn run(&mut self, operation: Operation) -> Ran {
        let plan = self.plan(operation).unwrap();
        self.ide.run_migration_plan(plan.id).unwrap();
        self.until("end of the run", |ide| ide.migration_running().is_none());
        (**self.ide.migration_ran().unwrap()).clone()
    }

    #[cfg(unix)]
    fn calls(&self) -> Vec<String> {
        let text = fs::read_to_string(self.home.join("calls")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}

#[test]
fn migrations_and_the_model_are_read_from_the_source() {
    let mut f = Fixture::new();
    let found = f.read();
    assert_eq!(found.sets.len(), 1, "{:#?}", found.sets);
    let set = &found.sets[0];
    assert_eq!(set.context, "ShopContext");
    assert_eq!(set.full_name.as_deref(), Some("Shop.Data.ShopContext"));
    let (path, line) = set.place.clone().unwrap();
    assert_eq!((path, line), (at(&f.root, "src/Data/ShopContext.cs"), 1));
    assert_eq!(found.units[set.unit].name, "Data");
    let programs: Vec<&str> = (set.programs.iter())
        .map(|p| found.units[*p].name.as_str())
        .collect();
    assert_eq!(programs, ["App"], "the other one does not use it");
    assert_eq!(set.version.as_deref(), Some("10"));
    let tool = set.tool.as_ref().unwrap();
    assert_eq!(tool.version.as_deref(), Some("10.0.1"));
    assert!(!set.factory);

    let ids: Vec<&str> = set.migrations.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["20260101000000_Initial", "20260102000000_Prices"]);
    let last = &set.migrations[1];
    assert!(last.path.ends_with("20260102000000_Prices.cs"));
    let steps = last.steps.as_ref().unwrap();
    assert_eq!(steps[0].text, "Remove column Teas.Price");
    assert_eq!(steps[0].risk, Risk::Loses);
    assert_eq!(found.nameless, 1, "the tool does not see it either");
    let (_, model) = set.model.as_ref().unwrap();
    assert_eq!(model.entities[0].table.as_deref(), Some("Teas"));
}

#[test]
fn what_is_not_saved_counts_and_has_to_be_saved_for_the_tool() {
    let mut f = Fixture::new();
    let path = at(&f.root, "src/Data/ShopContext.cs");
    let doc = f.ide.open_file(&path).unwrap();
    f.ide
        .edit(doc, ide_core::text::EditCommand::Type("// new\n".into()));
    let found = f.read();
    assert_eq!(found.sets[0].place.as_ref().unwrap().1, 2);
    let program = found.sets[0].programs[0];
    let why = (f.ide)
        .plan_migration(0, program, None, Operation::Pending)
        .unwrap_err();
    assert_eq!(why, "Save ShopContext.cs first. The tool reads the files.");
}

#[test]
fn projects_that_change_meanwhile_are_looked_for_again() {
    let mut f = Fixture::new();
    f.ide.read_migrations().unwrap();
    f.ide.drop_project_discovery_for_test();
    f.until("end of reading", |ide| !ide.reading_migrations());
    assert_eq!(f.ide.migrations().unwrap().0.sets.len(), 1);
}

#[test]
fn switched_off_it_is_gone() {
    let mut f = Fixture::new();
    let known = |ide: &Ide| ide.commands().iter().any(|c| c.id == SHOW);
    let shown = |ide: &Ide| ide.presentation().views().iter().any(|v| v.id == VIEW);
    assert!(known(&f.ide) && shown(&f.ide));
    assert!(f.ide.migrations().is_none(), "nobody asked");
    f.read();
    f.ide.read_migrations().unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!f.ide.reading_migrations() && f.ide.migrations().is_none());
    assert!(!known(&f.ide) && !shown(&f.ide));
    assert!(f.ide.read_migrations().is_err());
}

#[cfg(unix)]
#[test]
fn a_new_migration_is_made_in_a_copy_and_shown() {
    let mut f = Fixture::new();
    f.read();
    let add = |name: &str| Operation::Add { name: name.into() };
    let why = f.plan(add("Prices")).unwrap_err();
    assert_eq!(why, "There is a migration with this name.");
    assert!(f.plan(add("a b")).is_err());
    let plan = f.plan(add("Tags")).unwrap();
    assert_eq!(plan.commands.len(), 2);
    assert!(plan.commands[1].starts_with("dotnet ef migrations add Tags --json --project ../Data"));
    assert!(plan.network && !plan.reads_database);

    // Nothing runs where code may not run.
    let why = f.ide.run_migration_plan(plan.id).unwrap_err();
    assert!(why.contains("Trust the folder first"), "{why}");
    assert!(f.ide.run_migration_plan(plan.id + 1).is_err());
    assert!(f.calls().is_empty());

    f.ide.set_workspace_trust(true).unwrap();
    f.read();
    let ran = f.run(add("Tags"));
    let Ended::Proposed(proposal) = ran.ended else {
        panic!("{ran:#?}")
    };
    let mut names: Vec<String> = (proposal.changes.iter())
        .map(|c| {
            let path = match &c.target {
                ide_core::transaction::ChangeTarget::File { path, .. }
                | ide_core::transaction::ChangeTarget::NewFile { path } => path,
                other => panic!("{other:?}"),
            };
            let rest = path.strip_prefix(&f.root).unwrap();
            rest.to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "src/Data/Migrations/20270102000000_Tags.cs",
            "src/Data/Migrations/ShopContextModelSnapshot.cs"
        ],
        "only source of the project with the migrations"
    );
    assert!(proposal.resources.is_empty());
    let calls = f.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let place = calls[1].split('|').next().unwrap();
    assert!(place.ends_with("files/src/App"), "{place}");
    assert!(!Path::new(place).exists(), "the copy is gone");
    let now = fs::read_to_string(at(
        &f.root,
        "src/Data/Migrations/ShopContextModelSnapshot.cs",
    ));
    assert_eq!(now.unwrap(), SNAPSHOT, "nothing changed yet");
    assert!(!at(&f.root, "src/App/Other.cs").exists());
    f.read();
    assert!(
        f.ide.migration_ran().is_none(),
        "it was for what was there before"
    );
}

#[cfg(unix)]
#[test]
fn the_first_migration_brings_its_folder() {
    let mut f = Fixture::new();
    let folder = at(&f.root, "src/Data/Migrations");
    fs::remove_dir_all(&folder).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    assert!(f.read().sets[0].migrations.is_empty());
    let ran = f.run(Operation::Add {
        name: "First".into(),
    });
    let Ended::Proposed(proposal) = ran.ended else {
        panic!("{ran:#?}")
    };
    assert_eq!(proposal.changes.len(), 2);
    let make = ide_core::resources::ResourceOp::CreateFolder {
        path: folder.clone(),
    };
    assert_eq!(proposal.resources, [make]);
    f.ide.preview_proposal(&proposal).unwrap();
    f.ide.preview_proposal_resources(&proposal).unwrap();
    assert!(!folder.exists());
}

#[cfg(unix)]
#[test]
fn the_last_migration_is_taken_out_after_a_look() {
    let mut f = Fixture::new();
    f.ide.set_workspace_trust(true).unwrap();
    f.read();
    let plan = f.plan(Operation::Remove).unwrap();
    assert!(plan.reads_database, "and it says so");
    let ran = f.run(Operation::Remove);
    let Ended::Proposed(proposal) = ran.ended else {
        panic!("{ran:#?}")
    };
    assert!(proposal.changes.is_empty());
    assert_eq!(proposal.resources.len(), 2);
    assert!(at(&f.root, "src/Data/Migrations/20260102000000_Prices.cs").exists());
}

#[cfg(unix)]
#[test]
fn questions_are_answered_where_the_projects_are() {
    let mut f = Fixture::new();
    f.ide.set_workspace_trust(true).unwrap();
    f.ide
        .set_extension_setting(
            EXTENSION,
            "environment",
            ide_core::extensions::settings::SettingLayer::User,
            ide_core::extensions::settings::SettingData::Text("Staging".into()),
        )
        .unwrap();
    f.read();
    let ran = f.run(Operation::Pending);
    assert_eq!(ran.ended, Ended::Answered(Answer::Pending(true)));
    let call = f.calls().pop().unwrap();
    let folder = at(&f.root, "src/App");
    assert!(
        call.starts_with(&format!("{}|Staging|ef", folder.display())),
        "{call}"
    );

    let script = Operation::Script {
        from: None,
        to: Some("20260101000000_Initial".into()),
        any_state: false,
    };
    let ran = f.run(script);
    let sql = "CREATE TABLE Teas (Id INTEGER);";
    assert_eq!(ran.ended, Ended::Answered(Answer::Script(sql.into())));
    assert!(!ran.output.iter().any(|l| l.contains("CREATE")));

    let ran = f.run(Operation::Describe);
    let Ended::Failed(why) = &ran.ended else {
        panic!("{ran:#?}")
    };
    assert!(why.starts_with("No database provider."), "{why}");
    assert!(!format!("{ran:?}").contains("hunter2"), "{ran:?}");
}

#[cfg(unix)]
#[test]
fn a_run_is_stopped_with_the_extension() {
    let mut f = Fixture::new();
    f.ide.set_workspace_trust(true).unwrap();
    f.read();
    let plan = f
        .plan(Operation::Add {
            name: "Sleepy".into(),
        })
        .unwrap();
    f.ide.run_migration_plan(plan.id).unwrap();
    let home = f.home.clone();
    f.until("call", |_| home.join("calls").exists());
    assert_eq!(f.ide.migration_running().unwrap().view.id, plan.id);
    f.ide.cancel_migration_run();
    f.until("end", |ide| ide.migration_running().is_none());
    assert_eq!(f.ide.migration_ran().unwrap().ended, Ended::Cancelled);
    let plan = f.plan(Operation::Pending).unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.run_migration_plan(plan.id).is_err());
}

/// The real tool: a migration is added, kept, asked about and taken out,
/// and a program with the migrations is built. No database is made.
#[cfg(unix)]
#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn the_real_tool_does_all_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    write(&root, ".config/dotnet-tools.json", TOOLS);
    write(
        &root,
        "Shop.slnx",
        &SOLUTION.replace("  <Project Path=\"src/Other/Other.csproj\" />\n", ""),
    );
    let design = "<ItemGroup><PackageReference Include=\"Microsoft.EntityFrameworkCore.Design\" Version=\"10.0.0\" PrivateAssets=\"all\" />";
    write(
        &root,
        "src/App/App.csproj",
        &APP.replace("<ItemGroup>", design),
    );
    write(&root, "src/App/Program.cs", "return;\n");
    write(&root, "src/Data/Data.csproj", DATA);
    write(&root, "src/Data/Shop.cs", REAL);
    let restored = std::process::Command::new("dotnet")
        .args(["tool", "restore"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(restored.status.success(), "{restored:?}");

    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    let wait = |ide: &mut Ide, done: &dyn Fn(&Ide) -> bool| {
        let end = Instant::now() + Duration::from_secs(240);
        while !done(ide) {
            assert!(Instant::now() < end, "it takes too long");
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(20));
        }
    };
    let keep = |ide: &mut Ide, proposal: &ide_core::transaction::EditProposal| {
        let files = ide.preview_proposal(proposal).unwrap();
        let steps = ide.preview_proposal_resources(proposal).unwrap();
        ide.apply_reviewed_with_resources(proposal, &|_, _| true, &files, &steps)
            .unwrap();
        wait(ide, &|ide| {
            ide.resource_transactions()
                .iter()
                .all(|t| !t.running && t.failed.is_none())
        });
        assert!(ide.save_all().is_empty());
    };
    let read = |ide: &mut Ide| {
        ide.read_migrations().unwrap();
        wait(ide, &|ide| !ide.reading_migrations());
        assert_eq!(ide.migrations_failure(), None);
        (**ide.migrations().unwrap().0).clone()
    };
    let run = |ide: &mut Ide, operation: Operation| {
        let program = ide.migrations().unwrap().0.sets[0].programs[0];
        let plan = ide.plan_migration(0, program, None, operation).unwrap();
        ide.run_migration_plan(plan.id).unwrap();
        wait(ide, &|ide| ide.migration_running().is_none());
        let ran = (**ide.migration_ran().unwrap()).clone();
        println!("{} {:?}", ran.view.label, ran.took);
        ran
    };

    let found = read(&mut ide);
    assert_eq!(found.sets[0].context, "ShopContext");
    assert!(found.sets[0].migrations.is_empty() && found.sets[0].factory);
    let add = Operation::Add {
        name: "Initial".into(),
    };
    let ran = run(&mut ide, add);
    let Ended::Proposed(proposal) = ran.ended else {
        panic!("{ran:#?}")
    };
    assert_eq!(proposal.changes.len(), 3, "{proposal:#?}");
    assert!(!at(&root, "src/Data/Migrations").exists());
    keep(&mut ide, &proposal);

    let found = read(&mut ide);
    let set = &found.sets[0];
    assert_eq!(set.migrations.len(), 1);
    assert!(set.model.is_some(), "{set:#?}");
    let ran = run(&mut ide, Operation::Pending);
    assert_eq!(ran.ended, Ended::Answered(Answer::Pending(false)));
    let script = Operation::Script {
        from: None,
        to: None,
        any_state: false,
    };
    let ran = run(&mut ide, script);
    let Ended::Answered(Answer::Script(sql)) = &ran.ended else {
        panic!("{ran:#?}")
    };
    assert!(sql.contains("CREATE TABLE \"Teas\""), "{sql}");
    let ran = run(&mut ide, Operation::Describe);
    let Ended::Answered(Answer::Described(said)) = &ran.ended else {
        panic!("{ran:#?}")
    };
    assert!(said.iter().any(|(_, v)| v.ends_with("Sqlite")), "{said:?}");
    assert!(!format!("{ran:?}").contains("hunter2"), "{ran:?}");

    write(
        &root,
        "src/Data/Shop.cs",
        &REAL.replace("string Name", "string Title"),
    );
    read(&mut ide);
    let ran = run(&mut ide, Operation::Pending);
    assert_eq!(ran.ended, Ended::Answered(Answer::Pending(true)));

    let to = ide.migration_bundle_path(0).unwrap();
    write(&root, "src/Data/Shop.cs", REAL);
    read(&mut ide);
    let ran = run(&mut ide, Operation::Bundle { to: to.clone() });
    assert_eq!(ran.ended, Ended::Answered(Answer::Done), "{ran:#?}");
    assert!(to.metadata().unwrap().len() > 1_000_000);

    let ran = run(&mut ide, Operation::Remove);
    let Ended::Proposed(proposal) = ran.ended else {
        panic!("{ran:#?}")
    };
    assert_eq!(proposal.resources.len(), 3, "{proposal:#?}");
    keep(&mut ide, &proposal);
    assert!(read(&mut ide).sets[0].migrations.is_empty());
    for folder in ["", "src/App", "src/Data"] {
        assert!(!at(&root, folder).join("shop.db").exists());
    }
}

#[cfg(unix)]
const TOOLS: &str = r#"{ "version": 1, "isRoot": true, "tools": {
  "dotnet-ef": { "version": "10.0.0", "commands": ["dotnet-ef"] } } }
"#;

#[cfg(unix)]
const REAL: &str = r#"using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Design;
namespace Shop.Data;
public class Tea { public int Id { get; set; } public string Name { get; set; } = ""; }
public class ShopContext(DbContextOptions<ShopContext> o) : DbContext(o) {
  public DbSet<Tea> Teas => Set<Tea>();
}
public class ShopFactory : IDesignTimeDbContextFactory<ShopContext> {
  public ShopContext CreateDbContext(string[] args) => new(
    new DbContextOptionsBuilder<ShopContext>().UseSqlite("Data Source=shop.db;Password=hunter2").Options);
}
"#;
