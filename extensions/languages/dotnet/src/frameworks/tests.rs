use ide_language_api::frameworks::{
    FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_language_api::injection::{Asked, Counts, Lifetime, Provided, Wiring};
use ide_language_api::project_model::ProjectFacts;

use super::aspnetcore::{AspNetCore, join_group, join_route};
use super::efcore::EfCore;
use super::injection::Injection;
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
    let registered = facts(&Injection, "Program.cs", PROGRAM);
    let get = found.iter().find(|f| f.name == "GET /orders/{id}").unwrap();
    assert_eq!(
        get.link,
        Some(FactLink::Member {
            owner: Some("OrderEndpoints".into()),
            name: "Get".into()
        })
    );
    assert_eq!(
        names(&registered, FactKind::Service),
        vec![
            ("IOrders".into(), "Scoped: OrderService".into()),
            ("Clock".into(), "Singleton".into()),
            ("IMailer".into(), "Transient: SmtpMailer".into()),
            ("IReports".into(), "Scoped, from a factory".into()),
            ("Cleanup".into(), "Singleton".into()),
        ]
    );
    let orders = registered.iter().find(|f| f.name == "IOrders").unwrap();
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

fn provided(found: &[FrameworkFact]) -> Vec<Provided> {
    let wirings = found.iter().filter_map(|f| f.wiring.as_deref());
    wirings
        .filter_map(|w| match w {
            Wiring::Provides(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

fn asked(found: &[FrameworkFact]) -> Vec<Asked> {
    let wirings = found.iter().filter_map(|f| f.wiring.as_deref());
    wirings
        .filter_map(|w| match w {
            Wiring::Asks(a) => Some(a.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn registrations_say_type_lifetime_key_and_condition() {
    let src = r#"
services.AddScoped(typeof(IRepo<>), typeof(Repo<>));
services.AddScoped<App.IRepo<App.Order>, OrderRepo>();
services.AddKeyedSingleton<ICache, FastCache>("fast");
services.AddKeyedTransient(typeof(ICache), Keys.Slow, typeof(SlowCache));
services.TryAddSingleton<IClock, Clock>();
services.AddSingleton<IClock>(new TestClock());
services.AddSingleton(new Settings());
services.AddScoped<IReports>(sp => new Reports(sp));
services.AddScoped<IOther>(sp => Make(sp));
services.AddHostedService<Cleanup>();
services.AddHttpClient<IRates, Rates>(c => { });
services.AddHttpClient("plain");
services.Scan(s => s.FromAssemblyOf<Program>());
documents.Scan(5);
services.AddMediatR(c => c.RegisterServicesFromAssembly(typeof(Program).Assembly));
services.AddRefitClient<IRatesApi>();
services.AddOptions<Mail>();
services.AddControllers();
builder.RegisterAssemblyTypes(assembly);
"#;
    let found = facts(&Injection, "Program.cs", src);
    let rows: Vec<String> = (provided(&found).iter())
        .map(|p| {
            format!(
                "{} <- {} {}{}{}",
                p.services.join("|"),
                p.implementation.as_deref().unwrap_or("?"),
                p.lifetime_name,
                p.key
                    .as_ref()
                    .map(|k| format!(" key {k}"))
                    .unwrap_or_default(),
                if p.only_if_none { " spare" } else { "" }
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            "IRepo<> <- Repo<> Scoped",
            "IRepo<Order> <- OrderRepo Scoped",
            "ICache <- FastCache Singleton key fast",
            "ICache <- SlowCache Transient key Keys.Slow",
            "IClock <- Clock Singleton spare",
            "IClock <- TestClock Singleton",
            "Settings <- Settings Singleton",
            "IReports <- Reports Scoped",
            "IOther <- ? Scoped",
            "IHostedService <- Cleanup Singleton",
            "IRates <- Rates Transient",
        ]
    );
    let unread = found.iter().filter_map(|f| f.wiring.as_deref());
    let unread: Vec<&Wiring> = unread.filter(|w| matches!(w, Wiring::Unread(_))).collect();
    let unread: Vec<String> = (unread.into_iter())
        .filter_map(|w| match w {
            Wiring::Unread(u) => Some(format!("{} {:?}", u.what, u.of)),
            _ => None,
        })
        .collect();
    assert_eq!(
        unread,
        [
            "Scan looks for services in an assembly []",
            "AddMediatR looks for services in an assembly []",
            "AddRefitClient is not a call that Sorite knows [\"IRatesApi\"]",
            "RegisterAssemblyTypes looks for services in an assembly []",
        ]
    );

    let src = "s.AddDbContext<Shop>(o => o.UseSqlite(\"x\"));\ns.AddDbContextFactory<Log>(o => {}, ServiceLifetime.Singleton);";
    let all = provided(&facts(&EfCore, "Program.cs", src));
    let rows: Vec<(&str, Option<Lifetime>)> = (all.iter())
        .map(|p| (p.services[0].as_str(), p.lifetime))
        .collect();
    assert_eq!(
        rows,
        [
            ("Shop", Some(Lifetime::Scope)),
            ("Log", Some(Lifetime::Application)),
            ("IDbContextFactory<Log>", Some(Lifetime::Application)),
        ]
    );
}

#[test]
fn constructors_actions_endpoints_and_middleware_ask() {
    let src = r#"
public class Orders(IRepo<Order> repo, ILogger<Orders> log) : IOrders { }

public class Mail : IMail
{
    static Mail() { }
    public Mail() { }
    public Mail(IEnumerable<IRule> rules, [FromKeyedServices("fast")] ICache cache, string from, int? n, IClock? clock = null) { }
}

public class OrdersController : ControllerBase
{
    public OrdersController(IOrders orders) { }
    public IActionResult Get(int id, [FromServices] IReports reports, OrderQuery query) => Ok();
}

public class Timing
{
    public Timing(RequestDelegate next, IClock clock) { }
    public Task InvokeAsync(HttpContext context, IOrders orders) => next(context);
}

public static class Endpoints
{
    public static void Map(WebApplication app)
    {
        app.MapGet("/orders", (IOrders orders, IReports? reports, int page) => orders.All(page));
        app.MapPost("/orders", ([FromServices] IMail mail, Order order) => mail.Send(order));
        app.MapGet("/", () => "ok");
    }
}
"#;
    let all = asked(&facts(&Injection, "All.cs", src));
    let rows: Vec<String> = (all.iter())
        .map(|a| {
            let mut row = format!("{} -> {} {}", a.consumer, a.service, a.name);
            for (on, word) in [(a.many, " many"), (a.optional, " optional")] {
                row.push_str(if on { word } else { "" });
            }
            if let Some(key) = &a.key {
                row.push_str(&format!(" key {key}"));
            }
            format!("{row} {:?}", a.counts)
        })
        .collect();
    assert_eq!(
        rows,
        [
            "Orders -> IRepo<Order> repo IfConsumerIsProvided",
            "Orders -> ILogger<Orders> log IfConsumerIsProvided",
            "Mail -> IRule rules many IfConsumerIsProvided",
            "Mail -> ICache cache key fast IfConsumerIsProvided",
            "Mail -> IClock clock optional IfConsumerIsProvided",
            "OrdersController -> IOrders orders Always",
            "OrdersController.Get -> IReports reports Always",
            "Timing -> RequestDelegate next Always",
            "Timing -> IClock clock Always",
            "Timing -> IOrders orders Always",
            "GET /orders -> IOrders orders IfServiceIsProvided",
            "GET /orders -> IReports reports optional IfServiceIsProvided",
            "POST /orders -> IMail mail Always",
            "POST /orders -> Order order IfServiceIsProvided",
        ]
    );
    let page = "@page \"/\"\n@* @inject IHidden Hidden *@\n@inject IRepo<Order> Repo\n  @inject IClock Clock\n<p>@injected</p>\n";
    let found = facts(&Injection, "Pages/Index.razor", page);
    let all = asked(&found);
    assert!(
        all.iter()
            .all(|a| a.counts == Counts::Always && a.consumer == "Index")
    );
    let rows: Vec<(&str, u32, u32)> = (found.iter())
        .map(|f| (f.name.as_str(), f.line, f.character))
        .collect();
    assert_eq!(rows, [("IRepo<Order>", 2, 0), ("IClock", 3, 2)]);
}

/// The package of a provider brings EF Core along.
#[test]
fn ef_core_is_found_by_its_providers() {
    let text = "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><ItemGroup><PackageReference Include=\"Npgsql.EntityFrameworkCore.PostgreSQL\" Version=\"10.0.0\" /></ItemGroup></Project>";
    let facts = project(text);
    let input = ProjectInput {
        file: Some(("A.csproj", text)),
        target_frameworks: &[],
        facts: &facts,
    };
    let found = EfCore.detect(&input).unwrap();
    assert_eq!(found.version, None, "the version is that of the provider");
    assert!(
        found
            .evidence
            .ends_with("Npgsql.EntityFrameworkCore.PostgreSQL")
    );
}

#[test]
fn injection_is_found_in_what_hosts_and_in_libraries_that_register() {
    let detect = |text: &str| {
        let facts = project(text);
        let input = ProjectInput {
            file: Some(("A.csproj", text)),
            target_frameworks: &[],
            facts: &facts,
        };
        Injection.detect(&input).is_some()
    };
    assert!(detect("<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>"));
    assert!(detect(
        "<Project Sdk=\"Microsoft.NET.Sdk.Worker\"></Project>"
    ));
    assert!(detect(
        "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><PackageReference Include=\"Microsoft.Extensions.DependencyInjection.Abstractions\" Version=\"10.0.0\" /></ItemGroup></Project>"
    ));
    assert!(!detect("<Project Sdk=\"Microsoft.NET.Sdk\"></Project>"));
}
