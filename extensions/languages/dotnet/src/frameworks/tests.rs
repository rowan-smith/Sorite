use ide_language_api::frameworks::{
    FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_language_api::project_model::ProjectFacts;

use super::aspnetcore::{AspNetCore, join_group, join_route};
use super::efcore::EfCore;
use super::razor::Razor;

fn facts(module: &dyn FrameworkModule, rel: &str, text: &str) -> Vec<FrameworkFact> {
    let none = Vec::new;
    let input = FileInput {
        rel,
        text,
        declarations: &none,
    };
    let mut out = Vec::new();
    module.facts(&input, &mut out);
    out
}

fn names(facts: &[FrameworkFact], kind: FactKind) -> Vec<(String, String)> {
    facts
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| (f.name.clone(), f.detail.clone()))
        .collect()
}

const CONTROLLER: &str = r#"
using Microsoft.AspNetCore.Mvc;

namespace Shop.Controllers;

[ApiController]
[Route("api/[controller]")]
public class OrdersController : ControllerBase
{
    private readonly IOrders _orders;

    [HttpGet]
    public IActionResult List() => Ok();

    [HttpGet("{id:int}")]
    public IActionResult Get(int id) => Ok();

    [HttpPost]
    [Route("create")]
    public IActionResult Create() => Ok();

    // [HttpDelete("{id}")] in a comment is not an endpoint
    [NonAction]
    [HttpPut]
    public void Helper() { }

    private string Note = "[HttpGet(\"x\")]";
}
"#;

#[test]
fn controller_actions_combine_class_and_method_routes() {
    let found = facts(&AspNetCore, "Controllers/OrdersController.cs", CONTROLLER);
    assert_eq!(
        names(&found, FactKind::Endpoint),
        vec![
            ("GET /api/Orders".into(), "OrdersController.List".into()),
            (
                "GET /api/Orders/{id:int}".into(),
                "OrdersController.Get".into()
            ),
            (
                "POST /api/Orders/create".into(),
                "OrdersController.Create".into()
            ),
        ]
    );
    let get = &found[1];
    assert!(
        matches!(&get.link, Some(FactLink::Here { name, line, .. }) if name == "Get" && *line == 15)
    );
}

const PROGRAM: &str = r#"
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddScoped<IOrders, OrderService>();
builder.Services.AddSingleton<Clock>();
builder.Services.AddTransient(typeof(IMailer), typeof(SmtpMailer));
builder.Services.AddScoped<IReports>(sp => new Reports());
builder.Services.AddHostedService<Cleanup>();
builder.Services.Configure<SmtpOptions>(builder.Configuration.GetSection("Smtp"));
builder.Services.AddOptions<PaymentOptions>().BindConfiguration("Payments");
builder.Services.AddOptions<CacheOptions>().Bind(builder.Configuration.GetSection("Cache"));
builder.Services.AddDbContext<ShopContext>(o => o.UseSqlite("Data Source=shop.db"));

var app = builder.Build();
app.MapGet("/health", () => "ok");
var orders = app.MapGroup("/orders");
orders.MapGet("/{id}", OrderEndpoints.Get);
orders.MapPost("/", Create);
var admin = orders.MapGroup("admin");
admin.MapDelete("/{id}", (int id) => Results.NoContent());
// app.MapGet("/commented", () => "no");
app.Run();
"#;

#[test]
fn minimal_apis_registrations_and_options_are_read() {
    let found = facts(&AspNetCore, "Program.cs", PROGRAM);
    assert_eq!(
        names(&found, FactKind::Endpoint),
        vec![
            ("GET /health".into(), "inline handler".into()),
            ("GET /orders/{id}".into(), "OrderEndpoints.Get".into()),
            ("POST /orders/".into(), "Create".into()),
            ("DELETE /orders/admin/{id}".into(), "inline handler".into()),
        ]
    );
    let get = found.iter().find(|f| f.name == "GET /orders/{id}").unwrap();
    assert_eq!(
        get.link,
        Some(FactLink::Member {
            owner: Some("OrderEndpoints".into()),
            name: "Get".into()
        })
    );
    assert_eq!(
        names(&found, FactKind::Service),
        vec![
            ("IOrders".into(), "Scoped: OrderService".into()),
            ("Clock".into(), "Singleton".into()),
            ("IMailer".into(), "Transient: SmtpMailer".into()),
            ("IReports".into(), "Scoped, from a factory".into()),
            ("Cleanup".into(), "Singleton".into()),
        ]
    );
    let orders = found.iter().find(|f| f.name == "IOrders").unwrap();
    assert_eq!(
        orders.link,
        Some(FactLink::Type {
            name: "OrderService".into()
        })
    );
    assert_eq!(
        names(&found, FactKind::ConfigBinding),
        vec![
            ("Smtp".into(), "SmtpOptions".into()),
            ("Payments".into(), "PaymentOptions".into()),
            ("Cache".into(), "CacheOptions".into()),
        ]
    );
}

#[test]
fn duplicate_routes_are_found_whatever_the_parameter_names() {
    let text = r#"
app.MapGet("/orders/{id}", A.Get);
app.MapGet("/Orders/{orderId:int}", B.Get);
app.MapPost("/orders/{id}", A.Post);
"#;
    let found = facts(&AspNetCore, "Program.cs", text);
    let findings = AspNetCore.inspect(&found);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].facts, vec![0, 1]);
    assert_eq!(findings[0].rule, "aspnetcore/duplicate-route");
}

#[test]
fn launch_profiles_are_listed_with_their_urls() {
    let text = r#"{
  "profiles": {
    "http": {
      "commandName": "Project",
      "applicationUrl": "http://localhost:5080",
      "environmentVariables": { "ASPNETCORE_ENVIRONMENT": "Development" }
    },
    "IIS Express": { "commandName": "IISExpress" }
  }
}"#;
    let found = facts(&AspNetCore, "Properties/launchSettings.json", text);
    assert_eq!(
        names(&found, FactKind::LaunchProfile),
        vec![
            ("IIS Express".into(), "IISExpress".into()),
            (
                "http".into(),
                "Project, http://localhost:5080, Development".into()
            ),
        ]
    );
    assert_eq!(found[1].line, 2);
}

#[test]
fn routes_join_like_the_framework() {
    assert_eq!(join_route("api/x", "{id}"), "/api/x/{id}");
    assert_eq!(join_route("api/x", "/abs"), "/abs");
    assert_eq!(join_route("api/x", "~/root"), "/root");
    assert_eq!(join_route("", ""), "/");
    assert_eq!(join_route("/orders", "/"), "/");
    assert_eq!(join_group("/orders", "/"), "/orders/");
    assert_eq!(join_group("/orders", "{id}"), "/orders/{id}");
    assert_eq!(join_group("", "x"), "/x");
}

const CONTEXT: &str = r#"
using Microsoft.EntityFrameworkCore;

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options)
{
    public DbSet<Order> Orders => Set<Order>();
    public DbSet<Customer> Customers { get; set; } = null!;
    public int NotASet { get; set; }
}
"#;

const MIGRATION: &str = r#"
using Microsoft.EntityFrameworkCore.Migrations;

[DbContext(typeof(ShopContext))]
[Migration("20261201120000_Initial")]
public partial class Initial : Migration
{
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.CreateTable(
            name: "Customers",
            columns: table => new { Id = table.Column<int>(nullable: false) });
        migrationBuilder.CreateTable(name: "Orders", columns: table => new { });
    }
}
"#;

#[test]
fn contexts_entities_and_migrations_are_listed() {
    let found = facts(&EfCore, "Data/ShopContext.cs", CONTEXT);
    assert_eq!(
        names(&found, FactKind::Entity),
        vec![
            (
                "Order".into(),
                "ShopContext.Orders, table Orders by convention".into()
            ),
            (
                "Customer".into(),
                "ShopContext.Customers, table Customers by convention".into()
            ),
        ]
    );
    assert_eq!(
        names(&found, FactKind::DataContext),
        vec![("ShopContext".into(), "Order, Customer".into())]
    );
    let found = facts(&EfCore, "Migrations/20261201120000_Initial.cs", MIGRATION);
    assert_eq!(
        names(&found, FactKind::Migration),
        vec![(
            "20261201120000_Initial".into(),
            "Initial: creates Customers, Orders".into()
        )]
    );
    let found = facts(&EfCore, "Program.cs", PROGRAM);
    assert_eq!(
        names(&found, FactKind::Service),
        vec![("ShopContext".into(), "AddDbContext: data context".into())]
    );
}

#[test]
fn razor_pages_and_components_have_routes() {
    let text = "@page \"/counter\"\n@page \"/counter/{start:int}\"\n@* @page \"/hidden\" *@\n<h1>Counter</h1>\n@code { int count; }\n";
    let found = facts(&Razor, "Components/Pages/Counter.razor", text);
    assert_eq!(
        names(&found, FactKind::Component),
        vec![
            ("/counter".into(), "Counter".into()),
            ("/counter/{start:int}".into(), "Counter".into()),
        ]
    );
}

fn project(text: &str) -> ProjectFacts {
    let _ = text;
    ProjectFacts::default()
}

#[test]
fn detection_reads_the_sdk_packages_and_target_framework() {
    let facts = project("");
    let web = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.1" /></ItemGroup>
</Project>"#;
    let input = ProjectInput {
        file: Some(("Shop.csproj", web)),
        target_frameworks: &[],
        facts: &facts,
    };
    let asp = AspNetCore.detect(&input).unwrap();
    assert_eq!(asp.version.as_deref(), Some("10"));
    assert_eq!(asp.evidence, "Sdk=\"Microsoft.NET.Sdk.Web\"");
    let ef = EfCore.detect(&input).unwrap();
    assert_eq!(ef.version.as_deref(), Some("10"));
    let razor = Razor.detect(&input).unwrap();
    assert!(razor.needs_facts, "a web project may have no components");

    let lib = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFrameworks>net8.0;net9.0</TargetFrameworks></PropertyGroup></Project>"#;
    let input = ProjectInput {
        file: Some(("Lib.csproj", lib)),
        target_frameworks: &[],
        facts: &facts,
    };
    assert!(AspNetCore.detect(&input).is_none());
    assert!(EfCore.detect(&input).is_none());
    assert!(Razor.detect(&input).is_none());
    assert_eq!(super::dotnet_major(&input).as_deref(), Some("9"));
}

#[test]
fn versioned_groups_keep_their_prefix_and_versions_split_duplicates() {
    // As in Microsoft's eShop: groups with chained HasApiVersion calls.
    let src = r#"
public static class CatalogApi
{
    public static IEndpointRouteBuilder MapCatalogApi(this IEndpointRouteBuilder app)
    {
        var vApi = app.NewVersionedApi("Catalog");
        var api = vApi.MapGroup("api/catalog").HasApiVersion(1, 0).HasApiVersion(2, 0);
        var v1 = vApi.MapGroup("api/catalog").HasApiVersion(1, 0);
        var v2 = vApi.MapGroup("api/catalog").HasApiVersion(2, 0);
        v1.MapGet("/items", GetAllItemsV1).WithName("ListItems");
        v2.MapGet("/items", GetAllItems).WithName("ListItems-V2");
        api.MapGet("/types", GetTypes);
        api.MapGet("/types", GetTypesAgain).MapToApiVersion(2.0);
        return app;
    }
}
"#;
    let found = facts(&AspNetCore, "CatalogApi.cs", src);
    let routes: Vec<String> = found
        .iter()
        .filter(|f| f.kind == FactKind::Endpoint)
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(
        routes,
        [
            "GET /api/catalog/items (API version 1.0)",
            "GET /api/catalog/items (API version 2.0)",
            "GET /api/catalog/types (API versions 1.0, 2.0)",
            "GET /api/catalog/types (API version 2.0)",
        ]
    );
    let findings = AspNetCore.inspect(&found);
    // Only /types overlaps (version 2.0 is answered twice).
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].facts.len(), 2);
    assert!(findings[0].message.contains("/api/catalog/types"));
}

#[test]
fn actions_without_route_attributes_are_conventionally_routed() {
    let src = r#"
public class AccountController : Controller
{
    [HttpGet]
    public IActionResult Login(string returnUrl) => View();

    [HttpPost]
    public IActionResult Login(LoginInputModel model) => View();

    [HttpGet("account/denied")]
    public IActionResult AccessDenied() => View();
}
"#;
    let found = facts(&AspNetCore, "AccountController.cs", src);
    let routes = names(&found, FactKind::Endpoint);
    assert_eq!(routes[0].0, "GET /Account/Login");
    assert!(routes[0].1.contains("conventional route"));
    assert_eq!(routes[1].0, "POST /Account/Login");
    assert_eq!(
        routes[2],
        (
            "GET /account/denied".into(),
            "AccountController.AccessDenied".into()
        )
    );
    assert!(AspNetCore.inspect(&found).is_empty());
}
