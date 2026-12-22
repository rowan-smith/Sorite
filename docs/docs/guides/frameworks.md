---
title: Frameworks
description: Show the frameworks a project uses and what they declare (routes, service registrations, options, entities, migrations, components, launch profiles), with links from each route to its handler and each registration to its implementation.
---

# Frameworks

**Show Frameworks of the Current Project** detects the frameworks the current project uses and lists what they declare: HTTP routes, dependency-injection registrations, configuration bindings, database entities and migrations, routable components and launch profiles. Each route links to its handler and each registration to its implementation, so you can go from `GET /api/orders/{id}` straight to the method that answers it.

It reads files only. Nothing is built or run, and it does nothing until you ask.

## Where to find it

1. Open a file of the project (for example `Program.cs`).
2. Run **Show Frameworks of the Current Project** from the command palette (**Ctrl+Shift+P**) or the main menu.
3. The **Frameworks** window opens on the right. It is offered only while a scan exists; **Close Frameworks** removes it.

The window shows:

- **The detected frameworks**, with the version, what it was detected from (the project SDK or a package reference) and the versions Sorite has checked. A version outside that range, or an unknown one, is said in a warning: the facts may be incomplete.
- **Findings** across the project, such as two endpoints answering the same route.
- **One section per kind of fact** (Endpoints, Services, Injection points, Configuration, Launch profiles, Entities, Data contexts, Migrations, Components). Click a section title to fold it; type in **Filter facts** to narrow the rows.
- **Each row**: the fact (click it to open where it was read), its detail, its file and line, its basis, and its link: **Go to handler**, **Go to implementation**, **Go to injected type**, **Go to component**, **Go to entity class** and so on. When several declarations carry the name, each candidate is listed; when none does (a library type, for example), the row says so.

**Scan Again** reads the files again after you change them; **Cancel** stops a running scan.

## How sure the facts are

Every fact says its basis. Facts read from the source by the framework's conventions (attribute names, method names, string templates) are marked **by convention**. They are what the code says, not what the compiler resolved: a route built at run time, a registration made through a helper method or a type that shares its name with another is not seen or may link to several candidates.

Links prefer the declaration in the same project file's folder (one service of a solution does not link to another's class of the same name), and for a bare handler name, a method of the same file. In a workspace of several packages (an npm workspace, a Maven reactor), each framework reads only the packages it was detected in: the Vue module does not read the Angular package next to it.

:::info Compiler-backed facts
Facts resolved by the compiler (for example a registration's exact type, or what a lambda handler returns) need the .NET intelligence host proposed in [ADR 0108](../adr/0108-dotnet-intelligence-architecture.md). Until it is approved, every .NET fact is by convention.
:::

## .NET

| Framework | Versions checked | What is listed |
| --- | --- | --- |
| ASP.NET Core | 8, 9, 10, 11 | Controller actions (`[Route]` with `[HttpGet]` and the other verbs; `[controller]` and `[action]` replaced), conventionally routed actions (the default `{controller}/{action}` assumed, and said), minimal API endpoints (`MapGet`, `MapPost`, `MapPut`, `MapDelete`, `MapPatch`, with `MapGroup` prefixes and API versions from `HasApiVersion` and `MapToApiVersion`), service registrations (`AddScoped`, `AddTransient`, `AddSingleton`, their `TryAdd` and keyed forms, `AddHostedService`), options bindings (`Configure<T>(GetSection(…))`, `AddOptions<T>().BindConfiguration(…)` or `.Bind(GetSection(…))`), launch profiles from `Properties/launchSettings.json` |
| Entity Framework Core | 8, 9, 10, 11 | `DbContext` classes and their `DbSet<T>` entities (with the table name the convention gives), context registrations (`AddDbContext`, `AddDbContextPool`, `AddDbContextFactory`), migrations by their `[Migration]` id and the tables they create. Read-only. |
| Razor components (Blazor) and pages | 8, 9, 10, 11 | Routable components and pages from `@page "…"` in `.razor` and `.cshtml` files |

The findings are:

- **aspnetcore/duplicate-route**: two endpoints of one project answer the same verb and route (parameter names, constraints and case aside) for the same API version.

Detection reads the project file: `Sdk="Microsoft.NET.Sdk.Web"` or a `Microsoft.AspNetCore.*` package for ASP.NET Core, a `Microsoft.EntityFrameworkCore*` package for Entity Framework Core, and the Razor or Blazor WebAssembly SDK or a Components package for Razor. The version comes from the package reference, or from the highest target framework.

## Java

| Framework | Versions checked | What is listed |
| --- | --- | --- |
| Spring Boot | 3, 4 | Request mappings of `@RestController` and `@Controller` classes (`@GetMapping`, `@PostMapping`, `@PutMapping`, `@DeleteMapping`, `@PatchMapping`, `@RequestMapping` with a method, joined to the class's `@RequestMapping` prefix), beans (`@Component`, `@Service`, `@Repository`, `@Controller`, `@Configuration` classes with the interfaces they implement, and `@Bean` methods), injection points (the single or `@Autowired` constructor's parameters, `@Autowired`, `@Inject` and `@Resource` fields and setters), configuration (`@ConfigurationProperties` prefixes and `@Value` placeholders) |
| Jakarta Persistence (JPA) | 3 | `@Entity` classes with their table (from `@Table`, or the class name by convention, which the provider's naming strategy may change), relationships (`@OneToMany`, `@ManyToOne`, `@OneToOne`, `@ManyToMany`, with `mappedBy`), Spring Data repositories (`JpaRepository`, `CrudRepository` and the other repository interfaces) with their entity. Read-only. |

The findings are:

- **spring/duplicate-mapping**: two handler methods of one project map the same method and path.

Detection reads `pom.xml`, `build.gradle.kts` or `build.gradle`: the Spring Boot parent, plugin or a `spring-boot-starter-*` dependency for Spring Boot, and `jakarta.persistence-api`, `hibernate-core` or `spring-boot-starter-data-jpa` for JPA. The fixture is compiled with Maven for Spring Boot 3.5.16 and 4.2.1.

An injection point links to the injected type; when several beans implement an interface, Sorite does not decide which one Spring injects (qualifiers, `@Primary` and profiles are not evaluated), and the link lists the interface's declaration.

## JavaScript and TypeScript

| Framework | Versions checked | What is listed |
| --- | --- | --- |
| Node.js packages | 22 | Package scripts as `npm run …` launch profiles, and the `main` and `bin` entry points, linked to their files. The version is the `engines.node` range. |
| Express | 5 | Routes on `express()` applications and `Router()` instances (`get`, `post`, `put`, `delete`, `patch`, `all`, and `route(…)` chains), linked to the handler; routers mounted with `use(path, router)` are listed as mounts. |
| React | 19 | Function components (capitalised functions and constants returning JSX, also wrapped in `memo` or `forwardRef`; class components are not listed), and React Router routes: nested `<Route path element>` elements and route objects (`{ path, element }`, `Component` or `lazy`, with `children`) in files that contain JSX, linked to their component. |
| Angular | 22 | `@Component` classes with their selector and template file, `@Injectable` services, injection points (constructor parameters and `inject(…)` calls), and routes (`component`, `loadComponent`, `redirectTo`, nested `children`). |
| Vue | 3 | Single-file components (`.vue`) and Vue Router routes, including lazily imported components. |

Detection reads each package's `package.json`: a dependency on `express`, `react`, `@angular/core` or `vue`, and its major version. The fixture is an npm workspace with one package per framework, installed and type-checked with TypeScript 6.0 (the Vue package with `vue-tsc`).

A link names the imported declaration (TypeScript imports name `./orders.js` for `orders.ts`), or the imported file for a `.vue` component.

## Limits

- Facts are by convention; see [How sure the facts are](#how-sure-the-facts-are).
- Razor and Blazor editing intelligence (completion and diagnostics inside `.razor` files) is not provided: the Razor language tooling runs inside Microsoft's Roslyn language server, which needs the host proposed in ADR 0108. Only routes are read from Razor files.
- Package versions kept centrally in `Directory.Packages.props` are not read; the version then shows as unknown.
- A solution or workspace is detected as a whole: the framework list is the union of its project files, and facts are read only from the packages a framework was detected in.
- Configuration keys are not yet linked to `appsettings.json`; framework completion and run-configuration types are not contributed.
- A scan reads at most 20,000 files of the project, 1 MiB each, and keeps at most 10,000 facts; when it stops early the window says so.
- **Angular and Vue template intelligence** (completion, diagnostics and navigation inside templates) is not provided. Their language services were evaluated: Vue's language server 3 needs the editor to forward TypeScript requests to a separate TypeScript server, and Angular's needs an HTML language and a second server; Sorite has neither yet. Templates are read only for their file links.
- **React props navigation** is not a framework fact: go to a component's definition, and its props type, with the TypeScript server's navigation.
- A framework found in several packages of a workspace shows the first stated version.
- Python, Rust and C++ frameworks are not detected yet.
