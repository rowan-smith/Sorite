//! ASP.NET Core by convention: controller actions and minimal API
//! endpoints with their routes, dependency-injection registrations,
//! options bound to configuration sections, and launch profiles.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkFinding,
    FrameworkModule, FrameworkRun, FrameworkSpec, FrameworkStart, MAX_FACTS_PER_FILE, ProjectInput,
    clip, package_version,
};
use tree_sitter::Node;

use super::syntax::{
    argument, arguments, attribute_string, attributes, base_names, call, descendants,
    first_string_argument, name_of, parse, position, string_value, text, typeof_name,
};

pub const ID: &str = "sorite.dotnet.aspnetcore";

const SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "ASP.NET Core",
    versions: &["8", "9", "10", "11"],
    kinds: &[
        FactKind::Endpoint,
        FactKind::Service,
        FactKind::ConfigBinding,
        FactKind::LaunchProfile,
    ],
    extensions: &["cs"],
    file_names: &["launchSettings.json"],
    project_files: &[],
    rules: &["aspnetcore/duplicate-route"],
};

#[derive(Debug, Default)]
pub struct AspNetCore;

const VERBS: &[(&str, &str)] = &[
    ("HttpGet", "GET"),
    ("HttpPost", "POST"),
    ("HttpPut", "PUT"),
    ("HttpDelete", "DELETE"),
    ("HttpPatch", "PATCH"),
    ("HttpHead", "HEAD"),
    ("HttpOptions", "OPTIONS"),
];

const MAPS: &[(&str, &str)] = &[
    ("MapGet", "GET"),
    ("MapPost", "POST"),
    ("MapPut", "PUT"),
    ("MapDelete", "DELETE"),
    ("MapPatch", "PATCH"),
];

const LIFETIMES: &[(&str, &str)] = &[
    ("AddScoped", "Scoped"),
    ("AddTransient", "Transient"),
    ("AddSingleton", "Singleton"),
    ("TryAddScoped", "Scoped"),
    ("TryAddTransient", "Transient"),
    ("TryAddSingleton", "Singleton"),
    ("AddKeyedScoped", "Scoped"),
    ("AddKeyedTransient", "Transient"),
    ("AddKeyedSingleton", "Singleton"),
    ("AddHostedService", "Singleton"),
];

impl FrameworkModule for AspNetCore {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        if let Some(sdk) = super::sdk(project)
            && (sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.Web")
                || sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.BlazorWebAssembly"))
        {
            return Some(super::detected_with_runtime(
                project,
                format!("Sdk=\"{sdk}\""),
                false,
            ));
        }
        if project.file.is_some_and(|(_, t)| {
            t.contains("<FrameworkReference Include=\"Microsoft.AspNetCore.App\"")
        }) {
            return Some(super::detected_with_runtime(
                project,
                "FrameworkReference Microsoft.AspNetCore.App".into(),
                false,
            ));
        }
        package_version(project, "Microsoft.AspNetCore").map(|v| Detected {
            evidence: format!(
                "PackageReference Microsoft.AspNetCore.*{}",
                v.as_deref().map(|v| format!(" {v}")).unwrap_or_default()
            ),
            version: v
                .and_then(|v| v.split('.').next().map(str::to_owned))
                .or_else(|| super::dotnet_major(project)),
            needs_facts: false,
        })
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if input
            .file_name()
            .eq_ignore_ascii_case("launchSettings.json")
        {
            launch_profiles(input.text, out);
            return;
        }
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        for class in descendants(root, &["class_declaration"], 4096) {
            controller(class, src, out);
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
        }
        let invocations = descendants(root, &["invocation_expression"], 100_000);
        let groups = route_groups(&invocations, src);
        for inv in invocations {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let Some((name, types, receiver)) = call(inv, src) else {
                continue;
            };
            if let Some((_, verb)) = MAPS.iter().find(|(m, _)| *m == name) {
                minimal_api(inv, verb, receiver, &groups, src, out);
            } else if let Some((_, lifetime)) = LIFETIMES.iter().find(|(m, _)| *m == name) {
                registration(inv, &name, lifetime, &types, src, out);
            } else if name == "Configure" && types.len() == 1 {
                configure(inv, &types[0], src, out);
            } else if name == "BindConfiguration" || name == "Bind" {
                bind_options(inv, &name, src, out);
            }
        }
    }

    /// Only profiles that run the project: the others start IIS Express or
    /// a program of their own.
    fn run(&self, _rel: &str, fact: &FrameworkFact) -> Option<FrameworkRun> {
        let runs_project = fact.detail == "Project" || fact.detail.starts_with("Project, ");
        (fact.kind == FactKind::LaunchProfile && runs_project).then(|| FrameworkRun {
            name: fact.name.clone(),
            start: FrameworkStart::LaunchProfile {
                profile: fact.name.clone(),
            },
            folder: None,
        })
    }

    fn inspect(&self, facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        // Route → endpoints with their API versions (empty = all).
        let mut seen: HashMap<String, Vec<(usize, Vec<&str>)>> = HashMap::new();
        for (i, f) in facts.iter().enumerate() {
            if f.kind == FactKind::Endpoint && f.module == ID && !f.detail.contains(CONVENTIONAL) {
                let (route, versions) = split_versions(&f.name);
                seen.entry(normalise_route(route))
                    .or_default()
                    .push((i, versions));
            }
        }
        let overlap = |a: &[&str], b: &[&str]| {
            a.is_empty() || b.is_empty() || a.iter().any(|v| b.contains(v))
        };
        let mut out: Vec<FrameworkFinding> = seen
            .into_iter()
            .filter_map(|(route, all)| {
                // Endpoints that share a route and at least one version.
                let facts: Vec<usize> = all
                    .iter()
                    .filter(|(i, v)| all.iter().any(|(j, w)| j != i && overlap(v, w)))
                    .map(|(i, _)| *i)
                    .collect();
                (facts.len() > 1).then_some((route, facts))
            })
            .map(|(route, facts)| FrameworkFinding {
                rule: "aspnetcore/duplicate-route",
                message: format!(
                    "{} endpoints answer {route}: requests would be ambiguous",
                    facts.len()
                ),
                facts,
                basis: Basis::Convention,
            })
            .collect();
        out.sort_by(|a, b| a.facts.cmp(&b.facts));
        out
    }
}

/// Said in the detail of a conventionally routed action.
pub const CONVENTIONAL: &str = "conventional route {controller}/{action} assumed";

/// `GET /orders/{id:int}` and `GET /Orders/{orderId}` are the same route:
/// parameter names and constraints and case are left out.
fn normalise_route(name: &str) -> String {
    let name = split_versions(name).0;
    let mut out = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '{' => {
                depth += 1;
                if depth == 1 {
                    out.push_str("{}");
                }
            }
            '}' => depth -= 1,
            _ if depth == 0 => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out.trim_end_matches('/').to_owned()
}

/// `a` and `b` joined as route templates (`api/` + `{id}`), with a
/// leading `/`. A template starting with `/` or `~/` replaces the prefix.
pub fn join_route(prefix: &str, template: &str) -> String {
    let joined = if template.starts_with('/') || template.starts_with("~/") {
        template.trim_start_matches('~').to_owned()
    } else if prefix.is_empty() {
        template.to_owned()
    } else if template.is_empty() {
        prefix.to_owned()
    } else {
        format!("{}/{}", prefix.trim_end_matches('/'), template)
    };
    let joined = joined.trim_start_matches('/');
    format!("/{joined}")
}

/// A minimal API template under a route group: always appended to the
/// group's prefix (`/orders` + `/` → `/orders/`).
pub fn join_group(prefix: &str, template: &str) -> String {
    if prefix.is_empty() {
        return join_route("", template);
    }
    format!(
        "{}/{}",
        join_route("", prefix).trim_end_matches('/'),
        template.trim_start_matches('/')
    )
}

fn fact(
    kind: FactKind,
    name: String,
    detail: String,
    at: Node<'_>,
    src: &str,
    link: Option<FactLink>,
) -> FrameworkFact {
    let (line, character) = position(at, src);
    FrameworkFact {
        kind,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character,
        link,
        basis: Basis::Convention,
        module: ID,
        group: None,
    }
}

/// Controller actions: `[HttpGet("{id}")]` on methods of a class marked
/// `[ApiController]`, deriving from `Controller`/`ControllerBase` or
/// named `…Controller`.
fn controller(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(class_name) = name_of(class).map(|n| text(n, src).to_owned()) else {
        return;
    };
    let attrs = attributes(class, src);
    let bases = base_names(class, src);
    let is_controller = attrs
        .iter()
        .any(|(n, _)| n == "ApiController" || n == "Controller")
        || bases
            .iter()
            .any(|b| b == "Controller" || b == "ControllerBase")
        || (class_name.ends_with("Controller") && !bases.is_empty());
    if !is_controller || attrs.iter().any(|(n, _)| n == "NonController") {
        return;
    }
    let short = class_name
        .strip_suffix("Controller")
        .unwrap_or(&class_name)
        .to_owned();
    let prefixes: Vec<String> = attrs
        .iter()
        .filter(|(n, _)| n == "Route")
        .filter_map(|(_, a)| attribute_string(*a, src).map(|(s, _)| s))
        .collect();
    let attribute_routed = !prefixes.is_empty();
    let prefixes = if prefixes.is_empty() {
        vec![String::new()]
    } else {
        prefixes
    };
    let mut cursor = class.walk();
    let Some(body) = class
        .named_children(&mut cursor)
        .find(|c| c.kind() == "declaration_list")
    else {
        return;
    };
    let mut c2 = body.walk();
    for method in body
        .named_children(&mut c2)
        .filter(|c| c.kind() == "method_declaration")
    {
        let Some(name_node) = name_of(method) else {
            continue;
        };
        let method_name = text(name_node, src);
        let mattrs = attributes(method, src);
        if mattrs.iter().any(|(n, _)| n == "NonAction") {
            continue;
        }
        let action_route: Option<String> = mattrs
            .iter()
            .find(|(n, _)| n == "Route")
            .and_then(|(_, a)| attribute_string(*a, src).map(|(s, _)| s));
        for (attr_name, attr) in &mattrs {
            let Some((_, verb)) = VERBS.iter().find(|(v, _)| v == attr_name) else {
                continue;
            };
            let template = attribute_string(*attr, src)
                .map(|(s, _)| s)
                .or_else(|| action_route.clone());
            // No route attribute on the class or the action: the action
            // is reached through conventional routing, whose template the
            // app's startup code chooses; the default one is assumed.
            let conventional = !attribute_routed && template.is_none();
            let template = template.unwrap_or_default();
            for prefix in &prefixes {
                let (route, detail) = if conventional {
                    (
                        format!("/{short}/{method_name}"),
                        format!("{class_name}.{method_name}; {CONVENTIONAL}"),
                    )
                } else {
                    (
                        join_route(prefix, &template)
                            .replace("[controller]", &short)
                            .replace("[action]", method_name),
                        format!("{class_name}.{method_name}"),
                    )
                };
                let (line, character) = position(name_node, src);
                out.push(fact(
                    FactKind::Endpoint,
                    format!("{verb} {route}"),
                    detail,
                    *attr,
                    src,
                    Some(FactLink::Here {
                        name: method_name.to_owned(),
                        line,
                        character,
                    }),
                ));
            }
        }
    }
}

/// The calls chained after `inv` (`inv.A(x).B(y)`): each method name
/// with its invocation, and the outermost invocation of the chain.
fn chained<'t>(inv: Node<'t>, src: &str) -> (Node<'t>, Vec<(String, Node<'t>)>) {
    let mut chain = Vec::new();
    let mut at = inv;
    for _ in 0..64 {
        let Some(access) = at
            .parent()
            .filter(|p| p.kind() == "member_access_expression")
        else {
            break;
        };
        if access.child_by_field_name("expression") != Some(at) {
            break;
        }
        let Some(outer) = access
            .parent()
            .filter(|p| p.kind() == "invocation_expression")
        else {
            break;
        };
        let Some(name) = access.child_by_field_name("name") else {
            break;
        };
        chain.push((text(name, src).to_owned(), outer));
        at = outer;
    }
    (at, chain)
}

/// API versions named by `HasApiVersion(1, 0)` / `MapToApiVersion(2.0)`
/// calls in `chain` (Asp.Versioning), written as `1.0`.
fn api_versions(chain: &[(String, Node<'_>)], method: &str, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (name, inv) in chain {
        if name != method {
            continue;
        }
        let Some(args) = arguments(*inv) else {
            continue;
        };
        let mut cursor = args.walk();
        let parts: Vec<String> = args
            .named_children(&mut cursor)
            .map(|a| text(a, src).trim().to_owned())
            .collect();
        let version = if parts.len() == 2 && parts.iter().all(|p| p.parse::<u32>().is_ok()) {
            format!("{}.{}", parts[0], parts[1])
        } else {
            parts.join(", ")
        };
        if !version.is_empty() && !out.contains(&version) {
            out.push(version);
        }
    }
    out
}

/// A route group: its prefix and the API versions it declares.
#[derive(Debug, Clone, Default)]
struct Group {
    prefix: String,
    versions: Vec<String>,
}

/// `var g = app.MapGroup("/orders")` and nested groups, also with calls
/// chained after `MapGroup` (`.HasApiVersion(1, 0)`): variable name →
/// group, within the file.
fn route_groups(invocations: &[Node<'_>], src: &str) -> HashMap<String, Group> {
    let mut groups: HashMap<String, Group> = HashMap::new();
    for inv in invocations {
        let Some((name, _, receiver)) = call(*inv, src) else {
            continue;
        };
        if name != "MapGroup" {
            continue;
        }
        let Some(prefix) = arguments(*inv).and_then(|a| first_string_argument(a, src)) else {
            continue;
        };
        let (outermost, chain) = chained(*inv, src);
        // The variable it is assigned to.
        let Some(declarator) = outermost.parent().and_then(|p| {
            if p.kind() == "equals_value_clause" {
                p.parent()
            } else {
                Some(p)
            }
        }) else {
            continue;
        };
        if declarator.kind() != "variable_declarator" {
            continue;
        }
        let Some(var) = declarator
            .child_by_field_name("name")
            .or_else(|| declarator.named_child(0))
        else {
            continue;
        };
        let outer = receiver
            .filter(|r| r.kind() == "identifier")
            .and_then(|r| groups.get(text(r, src)).cloned())
            .unwrap_or_default();
        let mut versions = api_versions(&chain, "HasApiVersion", src);
        if versions.is_empty() {
            versions = outer.versions.clone();
        }
        groups.insert(
            text(var, src).to_owned(),
            Group {
                prefix: join_group(&outer.prefix, &prefix),
                versions,
            },
        );
    }
    groups
}

/// The suffix naming an endpoint's API versions: ` (API version 1.0)`.
fn version_suffix(versions: &[String]) -> String {
    match versions {
        [] => String::new(),
        [one] => format!(" (API version {one})"),
        many => format!(" (API versions {})", many.join(", ")),
    }
}

/// A route name split into its route and API versions (empty when the
/// endpoint names none, meaning every version).
fn split_versions(name: &str) -> (&str, Vec<&str>) {
    for marker in [" (API versions ", " (API version "] {
        if let Some(at) = name.find(marker) {
            let list = name[at + marker.len()..].trim_end_matches(')');
            return (&name[..at], list.split(", ").collect());
        }
    }
    (name, Vec::new())
}

/// `app.MapGet("/orders/{id}", handler)`.
fn minimal_api(
    inv: Node<'_>,
    verb: &str,
    receiver: Option<Node<'_>>,
    groups: &HashMap<String, Group>,
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    let Some(args) = arguments(inv) else {
        return;
    };
    let Some(route_node) = argument(args, 0) else {
        return;
    };
    let Some(template) = string_value(route_node, src) else {
        return;
    };
    let group = receiver
        .filter(|r| r.kind() == "identifier")
        .and_then(|r| groups.get(text(r, src)).cloned())
        .unwrap_or_default();
    let (_, chain) = chained(inv, src);
    let mut versions = api_versions(&chain, "MapToApiVersion", src);
    if versions.is_empty() {
        versions = group.versions.clone();
    }
    let route = join_group(&group.prefix, &template);
    let handler = argument(args, 1);
    let (detail, link) = match handler {
        Some(h) if h.kind().contains("lambda") => {
            let (line, character) = position(h, src);
            (
                "inline handler".to_owned(),
                Some(FactLink::Here {
                    name: "handler".into(),
                    line,
                    character,
                }),
            )
        }
        Some(h) if h.kind() == "identifier" => {
            let name = text(h, src).to_owned();
            (name.clone(), Some(FactLink::Member { owner: None, name }))
        }
        Some(h) if h.kind() == "member_access_expression" => {
            let owner = h
                .child_by_field_name("expression")
                .map(|e| super::syntax::simple_type_name(text(e, src)));
            let name = h
                .child_by_field_name("name")
                .map(|n| text(n, src).to_owned())
                .unwrap_or_default();
            (
                text(h, src).to_owned(),
                Some(FactLink::Member { owner, name }),
            )
        }
        _ => ("handler not recognised".to_owned(), None),
    };
    out.push(fact(
        FactKind::Endpoint,
        format!("{verb} {route}{}", version_suffix(&versions)),
        detail,
        route_node,
        src,
        link,
    ));
}

/// `services.AddScoped<IOrders, Orders>()`, `AddScoped<Orders>()`,
/// `AddScoped(typeof(IOrders), typeof(Orders))`.
fn registration(
    inv: Node<'_>,
    method: &str,
    lifetime: &str,
    types: &[String],
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    let (service, implementation) = match types {
        [one] => (one.clone(), one.clone()),
        [service, implementation] => (service.clone(), implementation.clone()),
        _ => {
            let Some(args) = arguments(inv) else {
                return;
            };
            // Keyed registrations take the key first.
            let skip = usize::from(method.starts_with("AddKeyed"));
            let service = argument(args, skip).and_then(|a| typeof_name(a, src));
            let implementation = argument(args, skip + 1).and_then(|a| typeof_name(a, src));
            match (service, implementation) {
                (Some(s), Some(i)) => (s, i),
                (Some(s), None) => (s.clone(), s),
                _ => return,
            }
        }
    };
    // A factory (`AddScoped<IA>(sp => new A())`) names no implementation
    // type: link to the service type.
    let factory = types.len() == 1
        && arguments(inv)
            .and_then(|a| argument(a, 0))
            .is_some_and(|a| a.kind().contains("lambda"));
    let detail = if factory {
        format!("{lifetime}, from a factory")
    } else if service == implementation {
        lifetime.to_owned()
    } else {
        format!("{lifetime}: {implementation}")
    };
    out.push(fact(
        FactKind::Service,
        service,
        detail,
        inv,
        src,
        Some(FactLink::Type {
            name: implementation,
        }),
    ));
}

/// `services.Configure<SmtpOptions>(config.GetSection("Smtp"))`.
fn configure(inv: Node<'_>, options: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(section) = arguments(inv)
        .and_then(|a| argument(a, 0))
        .and_then(|a| section_key(a, src))
    else {
        return;
    };
    out.push(fact(
        FactKind::ConfigBinding,
        section,
        options.to_owned(),
        inv,
        src,
        Some(FactLink::Type {
            name: options.to_owned(),
        }),
    ));
}

/// `AddOptions<T>().BindConfiguration("Key")` and
/// `AddOptions<T>().Bind(config.GetSection("Key"))`.
fn bind_options(inv: Node<'_>, method: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(args) = arguments(inv) else {
        return;
    };
    let section = if method == "BindConfiguration" {
        first_string_argument(args, src)
    } else {
        argument(args, 0).and_then(|a| section_key(a, src))
    };
    let Some(section) = section else {
        return;
    };
    // The options type from the `AddOptions<T>()` receiver.
    let mut options = None;
    let mut node = inv
        .child_by_field_name("function")
        .and_then(|f| f.child_by_field_name("expression"));
    while let Some(n) = node {
        if n.kind() == "invocation_expression"
            && let Some((name, types, receiver)) = call(n, src)
        {
            if name == "AddOptions" && types.len() == 1 {
                options = Some(types[0].clone());
                break;
            }
            node = receiver;
            continue;
        }
        break;
    }
    let Some(options) = options else {
        return;
    };
    out.push(fact(
        FactKind::ConfigBinding,
        section,
        options.clone(),
        inv,
        src,
        Some(FactLink::Type { name: options }),
    ));
}

/// `x.GetSection("Key")` (or `GetRequiredSection`) → `Key`.
fn section_key(node: Node<'_>, src: &str) -> Option<String> {
    if node.kind() != "invocation_expression" {
        return None;
    }
    let (name, _, _) = call(node, src)?;
    if name != "GetSection" && name != "GetRequiredSection" {
        return None;
    }
    first_string_argument(arguments(node)?, src)
}

/// Profiles of `Properties/launchSettings.json`.
fn launch_profiles(text: &str, out: &mut Vec<FrameworkFact>) {
    if text.len() > super::syntax::MAX_SOURCE {
        return;
    }
    let Some(json) = crate::launch_settings::parse(text) else {
        return;
    };
    let Some(profiles) = json.get("profiles").and_then(|p| p.as_object()) else {
        return;
    };
    for (name, profile) in profiles.iter().take(64) {
        let command = profile
            .get("commandName")
            .and_then(|c| c.as_str())
            .unwrap_or("Project");
        let mut detail = command.to_owned();
        if let Some(url) = profile.get("applicationUrl").and_then(|u| u.as_str()) {
            detail.push_str(&format!(", {url}"));
        }
        if let Some(env) = profile
            .get("environmentVariables")
            .and_then(|e| e.get("ASPNETCORE_ENVIRONMENT"))
            .and_then(|e| e.as_str())
        {
            detail.push_str(&format!(", {env}"));
        }
        let quoted = format!("\"{name}\"");
        let (line, character) = text
            .find(&quoted)
            .map(|at| {
                let line = text[..at].matches('\n').count() as u32;
                let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                (
                    line,
                    ide_language_api::relations::utf16_column(&text[start..], at - start),
                )
            })
            .unwrap_or((0, 0));
        out.push(FrameworkFact {
            kind: FactKind::LaunchProfile,
            name: clip(name),
            detail: clip(&detail),
            line,
            character,
            link: None,
            basis: Basis::Convention,
            module: ID,
            group: None,
        });
    }
}
