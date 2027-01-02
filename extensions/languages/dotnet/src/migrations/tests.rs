use super::*;
use ide_language_api::migrations::{Cardinality, Entity, short};

/// Written by `dotnet ef` 10.0.16 for `Shop.cs` beside them.
macro_rules! shop {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/migrations/", $name))
    };
}

fn model() -> Vec<Entity> {
    let read = read(shop!("ShopContextModelSnapshot.cs"));
    assert!(read.contexts.is_empty() && read.migrations.is_empty());
    let [model] = <[_; 1]>::try_from(read.models).unwrap();
    assert_eq!(model.context, "ShopContext");
    assert_eq!(model.written_by.as_deref(), Some("10.0.0"));
    assert!(!model.truncated);
    model.entities
}

#[test]
fn the_source_says_contexts_factories_and_migrations() {
    let read = super::read(shop!("Shop.cs"));
    assert_eq!(read.contexts.len(), 1);
    assert_eq!(read.contexts[0].full_name, "Shop.ShopContext");
    assert_eq!(read.contexts[0].line, 9);
    assert_eq!(read.factories, ["ShopContext"]);

    let steps = super::read(shop!("Initial.cs"));
    let first = &steps.migrations[0];
    assert_eq!((first.type_name.as_str(), &first.id), ("Initial", &None));
    let said: Vec<&str> = (first.steps.iter().flatten())
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(
        said,
        [
            "Create table Orders",
            "Create table Tag",
            "Create table Teas",
            "Create table OrderLine",
            "Create table TagTea",
            "Create index IX_OrderLine_TeaId on OrderLine",
            "Create index IX_TagTea_TeasId on TagTea",
            "Create index IX_Teas_Name on Teas",
        ]
    );
    assert!(first.steps.iter().flatten().all(|s| s.risk == Risk::None));

    let designer = super::read(shop!("Initial.Designer.cs"));
    let second = &designer.migrations[0];
    assert_eq!(second.type_name, "Initial");
    assert!(second.id.as_deref().unwrap().ends_with("_Initial"));
    assert_eq!(second.context.as_deref(), Some("ShopContext"));
    assert_eq!(second.steps, None, "the other file has them");
    assert!(designer.models.is_empty(), "not the model of now");
}

#[test]
fn the_snapshot_says_the_whole_model() {
    let all = model();
    let names: Vec<&str> = all.iter().map(|e| e.short()).collect();
    assert_eq!(
        names,
        [
            "Order",
            "OrderLine",
            "Tag",
            "Tea",
            "TagTea",
            "GreenTea",
            "Origin#Origin"
        ]
    );
    let of = |name: &str| all.iter().find(|e| e.short() == name).unwrap();

    let tea = of("Tea");
    assert_eq!(tea.table.as_deref(), Some("Teas"));
    assert_eq!(tea.key, ["Id"]);
    let said: Vec<String> = (tea.properties.iter())
        .map(|p| {
            format!(
                "{} {} {} {}{}",
                p.name,
                p.type_name,
                p.column_type.as_deref().unwrap_or("-"),
                if p.required { "required" } else { "optional" },
                if p.generated { " generated" } else { "" }
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            "Id int INTEGER required generated",
            "Discriminator string TEXT required",
            "Name string TEXT required",
            "Price decimal TEXT required",
        ]
    );
    assert_eq!(tea.properties[1].max_length, Some(8));
    assert_eq!(tea.indexes.len(), 1);
    assert!(tea.indexes[0].unique && tea.indexes[0].properties == ["Name"]);

    assert_eq!(of("GreenTea").base.as_deref(), Some("Shop.Tea"));
    let origin = of("Origin#Origin");
    assert_eq!(origin.owner.as_deref(), Some("Shop.Tea"));
    assert_eq!(origin.table.as_deref(), Some("Teas"));

    let line = of("OrderLine");
    assert_eq!(line.key, ["OrderId", "TeaId"]);
    let [order, tea] = &line.relations[..] else {
        panic!("{:?}", line.relations)
    };
    assert_eq!(short(&order.to), "Order");
    assert_eq!(order.cardinality, Cardinality::ManyToOne);
    assert_eq!(order.navigation.as_deref(), Some("Order"));
    assert_eq!(order.back.as_deref(), Some("Lines"));
    assert_eq!(order.foreign_key, ["OrderId"]);
    assert_eq!(order.on_delete.as_deref(), Some("Cascade"));
    assert!(order.required);
    assert_eq!(tea.back, None);
}

/// The same source with the providers for other databases, written by the
/// same tool.
#[test]
fn other_databases_say_the_same_model() {
    let sqlite = model();
    for (steps, snapshot, decimal) in [
        (
            shop!("sqlserver/Initial.cs"),
            shop!("sqlserver/ShopContextModelSnapshot.cs"),
            "decimal(18,2)",
        ),
        (
            shop!("postgresql/Initial.cs"),
            shop!("postgresql/ShopContextModelSnapshot.cs"),
            "numeric",
        ),
    ] {
        let said = |text: &str| -> Vec<String> {
            let read = super::read(text);
            let steps = read.migrations[0].steps.iter().flatten();
            steps.map(|s| s.text.clone()).collect()
        };
        let mut want = said(shop!("Initial.cs"));
        let mut is = said(steps);
        want.sort();
        is.sort();
        assert_eq!(is, want);

        let read = super::read(snapshot);
        let entities = &read.models[0].entities;
        assert_eq!(entities.len(), sqlite.len());
        for (is, want) in entities.iter().zip(&sqlite) {
            let names = |e: &Entity| -> Vec<(String, bool, bool)> {
                (e.properties.iter())
                    .map(|p| (p.name.clone(), p.required, p.generated))
                    .collect()
            };
            assert_eq!(names(is), names(want), "{}", want.name);
            assert_eq!((&is.name, &is.key), (&want.name, &want.key));
            assert_eq!(
                (&is.table, &is.base, &is.owner),
                (&want.table, &want.base, &want.owner)
            );
            let of = |e: &Entity| -> Vec<_> {
                (e.relations.iter())
                    .map(|r| (r.to.clone(), r.cardinality, r.foreign_key.clone()))
                    .collect()
            };
            assert_eq!(of(is), of(want), "{}", want.name);
            assert_eq!(is.indexes, want.indexes, "{}", want.name);
        }
        let tea = entities.iter().find(|e| e.short() == "Tea").unwrap();
        let price = tea.properties.iter().find(|p| p.name == "Price").unwrap();
        assert_eq!(price.column_type.as_deref(), Some(decimal));
    }
}

#[test]
fn what_other_models_have_is_read() {
    let text = r#"
[DbContext(typeof(global::Shop.Db))]
partial class DbModelSnapshot : ModelSnapshot {
  protected override void BuildModel(ModelBuilder modelBuilder) {
    modelBuilder.HasDefaultSchema("shop").HasAnnotation("ProductVersion", "8.0.11");
    modelBuilder.Entity("Shop.User", b => {
      b.Property<Guid?>("Ref").HasColumnName("reference").HasColumnType("uuid");
      b.Property<string>("Mail").HasMaxLength(200);
      b.Property<List<int>>("Marks");
      b.HasAlternateKey("Mail");
      b.HasIndex(new[] { "Mail", "Ref" }, "IX_Both").IsUnique(false);
      b.ToTable("Users", "shop", t => { t.HasCheckConstraint("c", "1=1"); });
      b.HasOne("Shop.Profile", "Profile").WithOne("User").HasForeignKey("Shop.User", "Ref").OnDelete(DeleteBehavior.SetNull);
      b.ComplexProperty(typeof(Dictionary<string, object>), "Home", "Shop.User.Home#Address", b1 => { b1.Property<string>("Street"); });
      b.ComplexProperty(typeof(Dictionary<string, object>), "Work", "Shop.User.Work#Address", b1 => { b1.Property<string>("Street"); });
    });
    modelBuilder.Entity("Shop.Report", b => { b.ToTable((string)null); b.ToView("reports", "shop"); });
  }
}"#;
    let read = read(text);
    let model = &read.models[0];
    assert_eq!(model.context, "Db");
    assert_eq!(model.written_by.as_deref(), Some("8.0.11"));
    let user = &model.entities[0];
    assert_eq!(user.table.as_deref(), Some("shop.Users"));
    assert_eq!(user.alternate_keys, [["Mail"]]);
    let required: Vec<bool> = user.properties.iter().map(|p| p.required).collect();
    assert_eq!(required, [false, false, false]);
    assert_eq!(user.properties[0].column.as_deref(), Some("reference"));
    assert_eq!(user.properties[1].max_length, Some(200));
    let index = &user.indexes[0];
    assert_eq!(index.properties, ["Mail", "Ref"]);
    assert_eq!(
        (index.name.as_deref(), index.unique),
        (Some("IX_Both"), false)
    );
    let profile = &user.relations[0];
    assert_eq!(profile.cardinality, Cardinality::OneToOne);
    assert_eq!(profile.foreign_key, ["Ref"]);
    assert!(!profile.required);
    let parts: Vec<_> = (model.entities.iter())
        .filter(|e| e.owner.is_some())
        .map(|e| (e.short(), e.properties.len()))
        .collect();
    assert_eq!(parts, [("Address#Home", 1), ("Address#Work", 1)]);
    let report = model.entities.last().unwrap();
    assert_eq!(report.view.as_deref(), Some("shop.reports"));
    assert_eq!(report.table, None);
}

#[test]
fn steps_say_what_can_lose_data() {
    let text = r#"
namespace A { public partial class Next : Migration {
  protected override void Up(MigrationBuilder mb) {
    mb.DropColumn(name: "Price", table: "Teas", schema: "shop");
    mb.AlterColumn<int>(name: "Grams", table: "Lines", nullable: false);
    mb.RenameColumn(name: "A", table: "T", newName: "B");
    if (ActiveProvider == "x") { mb.Sql("""
        UPDATE Teas SET Name = ''
        """); }
    mb.DropTable("Old");
    mb.DeleteData(table: "Tags", keyColumn: "Id", keyValue: 1);
    Helper.Fill(mb);
  }
  protected override void Down(MigrationBuilder mb) { mb.DropTable(name: "Never"); }
} }"#;
    let read = read(text);
    let steps = read.migrations[0].steps.as_ref().unwrap();
    let said: Vec<(&str, Risk)> = steps.iter().map(|s| (s.text.as_str(), s.risk)).collect();
    assert_eq!(
        said,
        [
            ("Remove column shop.Teas.Price", Risk::Loses),
            ("Change column Lines.Grams", Risk::CanLose),
            ("Rename column T.A to B", Risk::None),
            ("Run SQL: UPDATE Teas SET Name = ''", Risk::Unknown),
            ("Remove table Old", Risk::Loses),
            ("Remove rows from Tags", Risk::Loses),
            ("Run Helper.Fill(mb)", Risk::Unknown),
        ]
    );
}

fn target() -> Target {
    Target {
        project: "src/Data/Data.csproj".into(),
        startup: "src/App/App.csproj".into(),
        context: "Shop.ShopContext".into(),
        framework: None,
        environment: None,
        version: Some("10.0.0".into()),
        tool: Tool {
            version: Some("10.0.16".into()),
            manifest: None,
            folder: None,
        },
    }
}

#[test]
fn the_tool_is_called_from_the_program() {
    let plan = |operation: &Operation| EfMigrations.plan(&target(), operation).unwrap();
    let words = |operation: &Operation| plan(operation).steps[1].args.join(" ");
    let rest = "--project ../Data/Data.csproj --startup-project App.csproj --context Shop.ShopContext --prefix-output --no-color";
    let add = Operation::Add {
        name: "Prices".into(),
    };
    assert_eq!(
        words(&add),
        format!("ef migrations add Prices --json {rest}")
    );
    let add = plan(&add);
    assert_eq!(add.steps[0].args, ["restore", "App.csproj"]);
    assert_eq!(add.steps[1].cwd, Path::new("src/App"));
    assert!(add.network && !add.reads_database);
    assert!(plan(&Operation::Remove).reads_database);
    let script = |from: Option<&str>, to: Option<&str>, any_state| {
        words(&Operation::Script {
            from: from.map(str::to_owned),
            to: to.map(str::to_owned),
            any_state,
        })
    };
    assert_eq!(
        script(None, None, false),
        format!("ef migrations script {rest}")
    );
    assert_eq!(
        script(None, Some("B"), true),
        format!("ef migrations script 0 B --idempotent {rest}")
    );
    assert_eq!(
        script(Some("A"), None, false),
        format!("ef migrations script A {rest}")
    );

    let old = Target {
        version: Some("6.0.1".into()),
        ..target()
    };
    let why = EfMigrations.plan(&old, &Operation::Pending).unwrap_err();
    assert!(why.contains("needs Entity Framework Core 8"), "{why}");
    let many = Target {
        framework: Some("net10.0".into()),
        environment: Some("Staging".into()),
        ..target()
    };
    let plan = EfMigrations.plan(&many, &Operation::Describe).unwrap();
    assert!(plan.steps[1].args.join(" ").contains("--framework net10.0"));
    assert_eq!(plan.steps[1].env["ASPNETCORE_ENVIRONMENT"], "Staging");
    for name in ["", "1st", "a b", "a;b", "--force", "Migration"] {
        assert!(EfMigrations.check_name(name).is_err(), "{name}");
    }
    assert!(EfMigrations.check_name("Add_Prices2").is_ok());
}

#[test]
fn what_the_tool_printed_is_read() {
    let say = |operation: &Operation, out: &str, success| {
        EfMigrations.answer(
            operation,
            &Printed {
                out,
                err: &[],
                success,
            },
        )
    };
    let noise = "/w/App.csproj : warning NU1903: Package 'X' 1.0 has a known error: bad\n";
    let changed = format!(
        "{noise}error:   Changes have been made to the model since the last migration. Add a new migration.\n"
    );
    let pending = Operation::Pending;
    assert_eq!(say(&pending, &changed, false), Ok(Answer::Pending(true)));
    let same = "info:    No changes have been made to the model since the last migration.\n";
    assert_eq!(say(&pending, same, true), Ok(Answer::Pending(false)));
    let script = Operation::Script {
        from: None,
        to: None,
        any_state: false,
    };
    assert_eq!(
        say(
            &script,
            "info:    Build started...\ndata:    CREATE TABLE \"A\" (\ndata:        \"Id\" INTEGER\ndata:    );\ndata:    \n",
            true
        ),
        Ok(Answer::Script(
            "CREATE TABLE \"A\" (\n    \"Id\" INTEGER\n);\n".into()
        ))
    );
    let refused = "info:    System.NotSupportedException: x\nerror:   Not supported for SQLite.\n";
    assert_eq!(
        say(&script, refused, false),
        Err("Not supported for SQLite.".into())
    );
    let broken = "/w/A.cs(1,2): error CS1002: ; expected [/w/A.csproj]\n/w/A.cs(1,2): error CS1002: ; expected [/w/A.csproj]\n";
    assert_eq!(
        say(&script, broken, false),
        Err("/w/A.cs(1,2): error CS1002: ; expected [/w/A.csproj]".into())
    );
    let info = "data:    {\ndata:      \"type\": \"Shop.ShopContext\",\ndata:      \"providerName\": \"Microsoft.EntityFrameworkCore.Sqlite\",\ndata:      \"databaseName\": \"main\",\ndata:      \"dataSource\": \"shop.db\",\ndata:      \"options\": \"None\"\ndata:    }\n";
    let Ok(Answer::Described(said)) = say(&Operation::Describe, info, true) else {
        panic!()
    };
    assert_eq!(said.len(), 3);
    assert_eq!(said[2], ("Server or file".into(), "shop.db".into()));
}

#[test]
fn the_tool_of_the_project_comes_before_the_persons() {
    let dir = tempfile::tempdir().unwrap();
    let (repo, home) = (dir.path().join("repo"), dir.path().join("home"));
    let app = repo.join("src/App");
    std::fs::create_dir_all(&app).unwrap();
    let folders = [app.clone(), repo.join("src"), repo.clone()];
    assert_eq!(EfMigrations.tool(&folders, Some(&home)), None);
    let store = home.join(".dotnet/tools/.store/dotnet-ef");
    for version in ["9.0.4", "10.0.1"] {
        std::fs::create_dir_all(store.join(version)).unwrap();
    }
    let tool = EfMigrations.tool(&folders, Some(&home)).unwrap();
    assert_eq!(tool.version.as_deref(), Some("10.0.1"));
    assert_eq!(tool.folder, Some(home.join(".dotnet").join("tools")));
    std::fs::create_dir_all(repo.join(".config")).unwrap();
    let manifest = repo.join(".config/dotnet-tools.json");
    let text = r#"{"version":1,"isRoot":true,"tools":{"dotnet-ef":{"version":"8.0.2","commands":["dotnet-ef"]}}}"#;
    std::fs::write(&manifest, text).unwrap();
    let tool = EfMigrations.tool(&folders, Some(&home)).unwrap();
    assert_eq!(tool.version.as_deref(), Some("8.0.2"));
    assert_eq!(tool.manifest, Some(manifest));
}
