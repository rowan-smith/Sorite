//! P4-020: framework facts of a .NET web project (ASP.NET Core, Entity
//! Framework Core, Razor components), detected from the project file and
//! read by convention, with route-to-handler and registration-to-
//! implementation links resolved across the project.
//!
//! The fixture is a real project: the ignored test at the end builds it
//! with the .NET SDK for .NET 8, 9, 10 and 11.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::frameworks::{FrameworkReport, LinkTarget, ReportState};
use ide_core::languages::frameworks::{Basis, FactKind};
use ide_core::{Ide, IdeOptions, ProjectsState};

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFrameworks>net8.0;net9.0;net10.0;net11.0</TargetFrameworks>
    <Nullable>enable</Nullable>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net8.0'">
    <PackageReference Include="Microsoft.EntityFrameworkCore.InMemory" Version="8.0.11" />
    <PackageReference Include="Microsoft.EntityFrameworkCore.Relational" Version="8.0.11" />
  </ItemGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net9.0'">
    <PackageReference Include="Microsoft.EntityFrameworkCore.InMemory" Version="9.0.0" />
    <PackageReference Include="Microsoft.EntityFrameworkCore.Relational" Version="9.0.0" />
  </ItemGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net10.0'">
    <PackageReference Include="Microsoft.EntityFrameworkCore.InMemory" Version="10.0.0" />
    <PackageReference Include="Microsoft.EntityFrameworkCore.Relational" Version="10.0.0" />
  </ItemGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net11.0'">
    <PackageReference Include="Microsoft.EntityFrameworkCore.InMemory" Version="11.0.0" />
    <PackageReference Include="Microsoft.EntityFrameworkCore.Relational" Version="11.0.0" />
  </ItemGroup>
</Project>
"#;

const PROGRAM: &str = r#"using Microsoft.EntityFrameworkCore;
using Shop.Data;
using Shop.Endpoints;
using Shop.Services;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
builder.Services.AddRazorComponents();
builder.Services.AddScoped<IOrders, OrderService>();
builder.Services.AddSingleton<Clock>();
builder.Services.Configure<SmtpOptions>(builder.Configuration.GetSection("Smtp"));
builder.Services.AddDbContext<ShopContext>(o => o.UseInMemoryDatabase("shop"));

var app = builder.Build();
app.MapControllers();
app.MapGet("/health", () => "ok");
var orders = app.MapGroup("/orders");
orders.MapGet("/{id}", OrderEndpoints.Get);
app.MapRazorComponents<Shop.Components.App>();
app.Run();
"#;

const CONTROLLER: &str = r#"using Microsoft.AspNetCore.Mvc;
using Shop.Services;

namespace Shop.Controllers;

[ApiController]
[Route("api/[controller]")]
public class OrdersController(IOrders orders) : ControllerBase
{
    [HttpGet("{id:int}")]
    public ActionResult<int> Get(int id) => orders.Count() + id;

    [HttpPost]
    public IActionResult Create() => Ok();
}
"#;

const SERVICES: &str = r#"namespace Shop.Services;

public interface IOrders
{
    int Count();
}

public class OrderService : IOrders
{
    public int Count() => 0;
}

public class Clock
{
    public DateTime Now => DateTime.UtcNow;
}

public class SmtpOptions
{
    public string Host { get; set; } = "";
}
"#;

const ENDPOINTS: &str = r#"namespace Shop.Endpoints;

public static class OrderEndpoints
{
    public static IResult Get(int id) => Results.Ok(id);
}
"#;

const CONTEXT: &str = r#"using Microsoft.EntityFrameworkCore;

namespace Shop.Data;

public class Order
{
    public int Id { get; set; }
}

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Order> Orders => Set<Order>();
}
"#;

const MIGRATION: &str = r#"using Microsoft.EntityFrameworkCore.Infrastructure;
using Microsoft.EntityFrameworkCore.Migrations;
using Shop.Data;

namespace Shop.Migrations;

[DbContext(typeof(ShopContext))]
[Migration("20261201120000_Initial")]
public partial class Initial : Migration
{
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.CreateTable(
            name: "Orders",
            columns: table => new { Id = table.Column<int>(nullable: false) },
            constraints: table => table.PrimaryKey("PK_Orders", x => x.Id));
    }

    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropTable(name: "Orders");
    }
}
"#;

const APP: &str = r#"<!DOCTYPE html>
<html>
<body>
    <Routes />
</body>
</html>
"#;

const ROUTES: &str = r#"<Router AppAssembly="typeof(Program).Assembly">
    <Found Context="routeData"><RouteView RouteData="routeData" /></Found>
</Router>
"#;

const COUNTER: &str = r#"@page "/counter"

<h1>Counter: @count</h1>

<button @onclick="Add">Add</button>

@code {
    private int count;

    private void Add() => count++;
}
"#;

const IMPORTS: &str = "@using Microsoft.AspNetCore.Components.Routing\n@using Microsoft.AspNetCore.Components.Web\n@using Shop.Components\n";

const LAUNCH: &str = r#"{
  "profiles": {
    "http": {
      "commandName": "Project",
      "applicationUrl": "http://localhost:5080",
      "environmentVariables": { "ASPNETCORE_ENVIRONMENT": "Development" }
    }
  }
}
"#;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The fixture project in `root`.
fn shop(root: &Path) {
    for (rel, text) in [
        ("Shop.csproj", CSPROJ),
        ("Program.cs", PROGRAM),
        ("Controllers/OrdersController.cs", CONTROLLER),
        ("Services/Services.cs", SERVICES),
        ("Endpoints/OrderEndpoints.cs", ENDPOINTS),
        ("Data/ShopContext.cs", CONTEXT),
        ("Migrations/20261201120000_Initial.cs", MIGRATION),
        ("Components/App.razor", APP),
        ("Components/Routes.razor", ROUTES),
        ("Components/Pages/Counter.razor", COUNTER),
        ("Components/_Imports.razor", IMPORTS),
        ("Properties/launchSettings.json", LAUNCH),
        (
            "appsettings.json",
            "{ \"Smtp\": { \"Host\": \"localhost\" } }\n",
        ),
    ] {
        write(root, rel, text);
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn fixture(write_project: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    fs::create_dir_all(&root).unwrap();
    write_project(&root);
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch.native = false;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn report(f: &mut Fixture) -> FrameworkReport {
    let id = f
        .ide
        .framework_project_of(&f.root.join("Program.cs"))
        .expect("the project of Program.cs");
    f.ide.request_framework_facts(&id).unwrap();
    wait(&mut f.ide, "the framework scan", |ide| {
        ide.framework_report()
            .is_some_and(|r| r.state != ReportState::Running)
    });
    f.ide.framework_report().unwrap().clone()
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn frameworks_are_detected_with_their_versions() {
    let mut f = fixture(shop);
    let r = report(&mut f);
    assert_eq!(r.state, ReportState::Done);
    let found: Vec<(&str, Option<&str>, Option<bool>)> = r
        .frameworks
        .iter()
        .map(|d| (d.name, d.version.as_deref(), d.version_supported()))
        .collect();
    assert_eq!(
        found,
        vec![
            ("ASP.NET Core", Some("11"), Some(true)),
            ("Dependency injection", Some("11"), Some(true)),
            ("Entity Framework Core", Some("8"), Some(true)),
            (
                "Razor components (Blazor) and pages",
                Some("11"),
                Some(true)
            ),
        ]
    );
    assert!(r.facts.iter().all(|f| f.basis == Basis::Convention));
}

#[test]
fn routes_lead_to_handlers_and_registrations_to_implementations() {
    let mut f = fixture(shop);
    let r = report(&mut f);
    let endpoints: Vec<(String, String)> = r
        .of_kind(FactKind::Endpoint)
        .map(|(_, e)| {
            let to = match &e.link {
                Some(LinkTarget::Resolved(p)) => {
                    format!("{}:{} {}", rel(&f.root, &p.path), p.line, p.name)
                }
                other => format!("{other:?}"),
            };
            (e.name.clone(), to)
        })
        .collect();
    assert_eq!(
        endpoints,
        vec![
            (
                "GET /api/Orders/{id:int}".into(),
                "Controllers/OrdersController.cs:10 Get".into()
            ),
            (
                "POST /api/Orders".into(),
                "Controllers/OrdersController.cs:13 Create".into()
            ),
            ("GET /health".into(), "Program.cs:15 handler".into()),
            (
                "GET /orders/{id}".into(),
                "Endpoints/OrderEndpoints.cs:4 Get".into()
            ),
        ]
    );
    let services: Vec<(String, String)> = r
        .of_kind(FactKind::Service)
        .map(|(_, s)| {
            let to = match &s.link {
                Some(LinkTarget::Resolved(p)) => {
                    format!("{}:{} {}", rel(&f.root, &p.path), p.line, p.name)
                }
                other => format!("{other:?}"),
            };
            (s.name.clone(), to)
        })
        .collect();
    assert_eq!(
        services,
        vec![
            (
                "IOrders".into(),
                "Services/Services.cs:7 OrderService".into()
            ),
            ("Clock".into(), "Services/Services.cs:12 Clock".into()),
            (
                "ShopContext".into(),
                "Data/ShopContext.cs:9 ShopContext".into()
            ),
        ]
    );
    let config: Vec<_> = r
        .of_kind(FactKind::ConfigBinding)
        .map(|(_, c)| (c.name.clone(), c.detail.clone()))
        .collect();
    assert_eq!(config, vec![("Smtp".into(), "SmtpOptions".into())]);
}

#[test]
fn entities_migrations_components_and_profiles_are_listed() {
    let mut f = fixture(shop);
    let r = report(&mut f);
    let of = |kind| -> Vec<String> { r.of_kind(kind).map(|(_, x)| x.name.clone()).collect() };
    assert_eq!(of(FactKind::DataContext), vec!["ShopContext"]);
    assert_eq!(of(FactKind::Entity), vec!["Order"]);
    assert_eq!(of(FactKind::Migration), vec!["20261201120000_Initial"]);
    assert_eq!(of(FactKind::Component), vec!["/counter"]);
    assert_eq!(of(FactKind::LaunchProfile), vec!["http"]);
    let migration = r.of_kind(FactKind::Migration).next().unwrap().1;
    assert_eq!(migration.detail, "Initial: creates Orders");
    assert!(r.findings.is_empty());
}

#[test]
fn a_duplicate_route_is_a_finding_and_unknown_types_stay_unresolved() {
    let mut f = fixture(|root| {
        shop(root);
        write(
            root,
            "Program.cs",
            &PROGRAM.replace(
                "app.Run();",
                "app.MapGet(\"/Health\", () => \"again\");\nbuilder.Services.AddScoped<IMissing, NotHere>();\napp.Run();",
            ),
        );
    });
    let r = report(&mut f);
    assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
    let names: Vec<&str> = r.findings[0]
        .facts
        .iter()
        .map(|i| r.facts[*i].name.as_str())
        .collect();
    assert_eq!(names, vec!["GET /health", "GET /Health"]);
    let missing = r.facts.iter().find(|f| f.name == "IMissing").unwrap();
    assert!(
        matches!(&missing.link, Some(LinkTarget::Unresolved(why)) if why.contains("NotHere")),
        "{:?}",
        missing.link
    );
}

#[test]
fn a_plain_library_has_no_frameworks() {
    let mut f = fixture(|root| {
        write(
            root,
            "Lib.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>\n",
        );
        write(
            root,
            "Program.cs",
            "public static class Lib { public static void MapGet(string a, object b) {} }\n",
        );
    });
    let r = report(&mut f);
    assert_eq!(r.state, ReportState::Done);
    assert!(r.frameworks.is_empty());
    assert!(r.facts.is_empty(), "nothing is read without a framework");
    assert_eq!(r.files_read, 0);
}

/// The fixture builds for .NET 8 and .NET 10 with the SDK (packages
/// restored from NuGet), so the conventions are checked against code the
/// frameworks accept.
#[test]
#[ignore = "requires the .NET SDK (11) and NuGet access"]
fn the_fixture_builds_for_every_supported_version() {
    let dir = tempfile::tempdir().unwrap();
    shop(dir.path());
    let dotnet = std::env::var_os("DOTNET_ROOT")
        .map(|r| PathBuf::from(r).join("dotnet"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("dotnet"));
    let out = std::process::Command::new(dotnet)
        .args(["build", "-nologo", "-v", "quiet"])
        .current_dir(dir.path())
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for tfm in ["net8.0", "net9.0", "net10.0", "net11.0"] {
        assert!(
            dir.path()
                .join("bin/Debug")
                .join(tfm)
                .join("Shop.dll")
                .exists(),
            "{tfm} built"
        );
    }
}

/// Advisory measurement on a real workspace: every project of
/// `SORITE_FRAMEWORK_CORPUS` is scanned once; time, files read and fact
/// counts are printed for the ledger.
#[test]
#[ignore = "measurement; set SORITE_FRAMEWORK_CORPUS to a .NET workspace"]
fn measure_framework_scan_on_a_corpus() {
    let Some(root) = std::env::var_os("SORITE_FRAMEWORK_CORPUS") else {
        return;
    };
    let root = ide_core::workspace::canonicalize(Path::new(&root)).unwrap();
    let config = tempfile::tempdir().unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(config.path().to_path_buf()));
    options.watch.native = false;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(found) = ide.projects().clone() else {
        unreachable!()
    };
    let (mut facts, mut files, mut total) = (0, 0, Duration::ZERO);
    for project in &found.projects {
        let start = Instant::now();
        if ide.request_framework_facts(&project.id).is_err() {
            continue;
        }
        wait(&mut ide, "the framework scan", |ide| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
        let took = start.elapsed();
        let r = ide.framework_report().unwrap();
        if r.frameworks.is_empty() {
            continue;
        }
        let names: Vec<String> = r
            .frameworks
            .iter()
            .map(|f| format!("{} {}", f.name, f.version.as_deref().unwrap_or("?")))
            .collect();
        let resolved = r
            .facts
            .iter()
            .filter(|f| matches!(f.link, Some(LinkTarget::Resolved(_))))
            .count();
        let linked = r.facts.iter().filter(|f| f.link.is_some()).count();
        println!(
            "{}: {:?}; {} facts ({resolved}/{linked} links resolved), {} files, {} findings, {took:?}",
            project.id,
            names,
            r.facts.len(),
            r.files_read,
            r.findings.len()
        );
        for f in &r.frameworks {
            println!("  {} {:?}: {}", f.name, f.version, f.evidence);
        }
        for finding in &r.findings {
            println!("  finding {}: {}", finding.rule, finding.message);
            for &i in &finding.facts {
                let place = &r.facts[i].place;
                println!(
                    "    at {}:{}",
                    place
                        .path
                        .strip_prefix(&root)
                        .unwrap_or(&place.path)
                        .display(),
                    place.line + 1
                );
            }
        }
        if std::env::var_os("SORITE_FRAMEWORK_VERBOSE").is_some() {
            for f in &r.facts {
                println!(
                    "  {:?} {} | {} | {}:{} | {:?}",
                    f.kind,
                    f.name,
                    f.detail,
                    f.place
                        .path
                        .strip_prefix(&root)
                        .unwrap_or(&f.place.path)
                        .display(),
                    f.place.line + 1,
                    f.link
                );
            }
        }
        facts += r.facts.len();
        files += r.files_read;
        total += took;
    }
    println!("total: {facts} facts, {files} files read, {total:?}");
}

/// Two services of one solution: each is its own unit, so the same route
/// in both is not a conflict, and a registration links to the
/// implementation of its own service.
fn two_services(root: &Path) {
    fs::write(
        root.join("Shop.sln"),
        "Microsoft Visual Studio Solution File, Format Version 12.00\n\
         Project(\"{9A19103F-16F7-4668-BE54-9A1E7A4F7556}\") = \"A\", \"A\\A.csproj\", \"{11111111-1111-1111-1111-111111111111}\"\nEndProject\n\
         Project(\"{9A19103F-16F7-4668-BE54-9A1E7A4F7556}\") = \"B\", \"B\\B.csproj\", \"{22222222-2222-2222-2222-222222222222}\"\nEndProject\n",
    )
    .unwrap();
    for name in ["A", "B"] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(format!("{name}.csproj")),
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>\n",
        )
        .unwrap();
        fs::write(
            dir.join("Program.cs"),
            "var builder = WebApplication.CreateBuilder(args);\n\
             builder.Services.AddScoped<IClock, Clock>();\n\
             var app = builder.Build();\n\
             app.MapGet(\"/health\", () => \"ok\");\n\
             app.Run();\n\
             interface IClock {}\n\
             class Clock : IClock {}\n",
        )
        .unwrap();
    }
}

#[test]
fn units_of_a_solution_are_inspected_and_linked_separately() {
    let mut f = fixture(two_services);
    let id = f
        .ide
        .framework_project_of(&f.root.join("A/Program.cs"))
        .expect("the project of A/Program.cs");
    f.ide.request_framework_facts(&id).unwrap();
    wait(&mut f.ide, "the framework scan", |ide| {
        ide.framework_report()
            .is_some_and(|r| r.state != ReportState::Running)
    });
    let r = f.ide.framework_report().unwrap().clone();
    let services: Vec<(String, String)> = r
        .of_kind(FactKind::Service)
        .map(|(_, s)| {
            let to = match &s.link {
                Some(LinkTarget::Resolved(p)) => rel(&f.root, &p.path),
                other => format!("{other:?}"),
            };
            (rel(&f.root, &s.place.path), to)
        })
        .collect();
    // The solution is one project with a unit per project file.
    assert_eq!(r.of_kind(FactKind::Endpoint).count(), 2);
    assert!(r.findings.is_empty(), "{:?}", r.findings);
    assert_eq!(
        services,
        vec![
            ("A/Program.cs".into(), "A/Program.cs".into()),
            ("B/Program.cs".into(), "B/Program.cs".into()),
        ]
    );
}
