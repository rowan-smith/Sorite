//! Dependency injection of .NET by convention
//! (`Microsoft.Extensions.DependencyInjection`): registrations with their
//! lifetime and key, and who asks for services: constructors of what is
//! registered, controllers, endpoints, middleware and Razor files.
//!
//! Registrations that are found while the program runs (a search through
//! an assembly, another container) are named and not read.

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput, clip, package_version,
};
use ide_language_api::injection::{
    Asked, Counts, InjectionRules, Lifetime, Provided, Unread, Wiring, type_key,
};
use ide_language_api::relations::utf16_column;
use tree_sitter::Node;

use super::syntax::{
    argument, arguments, attributes, base_names, call, classes_and_calls, descendants, last_named,
    name_of, parse, position, simple_type_name, string_value, text, type_keys,
};

pub const ID: &str = "sorite.dotnet.injection";

const SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Dependency injection",
    versions: &["8", "9", "10", "11"],
    kinds: &[FactKind::Service, FactKind::Injection],
    extensions: &["cs", "razor", "cshtml"],
    file_names: &[],
    project_files: &[],
    rules: &[],
};

/// How the built-in container of .NET matches. Shared with the modules
/// whose registrations go into the same container.
pub static RULES: InjectionRules = InjectionRules {
    id: "dotnet",
    last_wins: true,
    answers_itself: false,
    holding_shorter_fails: true,
    cycles_fail: true,
    absence_fails: true,
    own: &[
        "IServiceProvider",
        "IServiceScopeFactory",
        "IServiceProviderIsService",
        "IConfiguration",
        "IConfigurationRoot",
        "ILogger",
        "ILoggerFactory",
        "IOptions",
        "IOptionsSnapshot",
        "IOptionsMonitor",
        "IOptionsFactory",
        "IHostEnvironment",
        "IWebHostEnvironment",
        "IHostApplicationLifetime",
        "RequestDelegate",
        "NavigationManager",
        "IJSRuntime",
    ],
};

/// What the container calls a lifetime.
pub(super) fn word(lifetime: Lifetime) -> &'static str {
    match lifetime {
        Lifetime::Application => "Singleton",
        Lifetime::Scope => "Scoped",
        Lifetime::Each => "Transient",
    }
}

const METHODS: &[(&str, Lifetime)] = &[
    ("AddScoped", Lifetime::Scope),
    ("AddTransient", Lifetime::Each),
    ("AddSingleton", Lifetime::Application),
    ("TryAddScoped", Lifetime::Scope),
    ("TryAddTransient", Lifetime::Each),
    ("TryAddSingleton", Lifetime::Application),
    ("AddKeyedScoped", Lifetime::Scope),
    ("AddKeyedTransient", Lifetime::Each),
    ("AddKeyedSingleton", Lifetime::Application),
    ("TryAddKeyedScoped", Lifetime::Scope),
    ("TryAddKeyedTransient", Lifetime::Each),
    ("TryAddKeyedSingleton", Lifetime::Application),
    ("AddHostedService", Lifetime::Application),
    ("AddHttpClient", Lifetime::Each),
];

/// Calls that register what only the running program knows.
const UNREAD: &[(&str, &str)] = &[
    ("RegisterAssemblyTypes", "looks for services in an assembly"),
    (
        "RegisterAssemblyModules",
        "looks for modules in an assembly",
    ),
    (
        "AddServicesFromAssembly",
        "looks for services in an assembly",
    ),
    ("TryAddEnumerable", "adds service descriptors"),
];

const MAPS: &[&str] = &[
    "MapGet",
    "MapPost",
    "MapPut",
    "MapDelete",
    "MapPatch",
    "MapMethods",
];

/// Classes that the framework makes without a registration.
const MADE: &[&str] = &[
    "Hub",
    "PageModel",
    "ViewComponent",
    "ComponentBase",
    "LayoutComponentBase",
    "OwningComponentBase",
];

#[derive(Debug, Default)]
pub struct Injection;

impl FrameworkModule for Injection {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let sdk = super::sdk(project).unwrap_or_default();
        let hosts = ["Web", "Worker", "BlazorWebAssembly"];
        if (sdk.strip_prefix("Microsoft.NET.Sdk."))
            .is_some_and(|s| hosts.iter().any(|h| h.eq_ignore_ascii_case(s)))
        {
            let evidence = format!("Sdk=\"{sdk}\"");
            return Some(super::detected_with_runtime(project, evidence, true));
        }
        for id in [
            "Microsoft.Extensions.DependencyInjection",
            "Microsoft.Extensions.Hosting",
        ] {
            if let Some(version) = package_version(project, id) {
                return Some(Detected {
                    evidence: format!("PackageReference {id}"),
                    version: version
                        .and_then(|v| v.split('.').next().map(str::to_owned))
                        .or_else(|| super::dotnet_major(project)),
                    needs_facts: true,
                });
            }
        }
        let shared = "<FrameworkReference Include=\"Microsoft.AspNetCore.App\"";
        (project.file.is_some_and(|(_, t)| t.contains(shared)))
            .then(|| super::detected_with_runtime(project, "FrameworkReference".into(), true))
    }

    fn injection(&self) -> Option<&'static InjectionRules> {
        Some(&RULES)
    }

    fn reads_whole_project(&self) -> bool {
        true
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.rel.to_ascii_lowercase().ends_with(".cs") {
            razor(input, out);
            return;
        }
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let (classes, calls) = classes_and_calls(root);
        for class in classes {
            class_asks(class, src, out);
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
        }
        for inv in calls {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let Some((name, _, receiver)) = call(inv, src) else {
                continue;
            };
            if let Some((_, lifetime)) = METHODS.iter().find(|(m, _)| *m == name) {
                registration(inv, &name, *lifetime, src, out);
            } else if MAPS.contains(&name.as_str()) {
                endpoint_asks(inv, &name, src, out);
            } else if let Some((_, what)) = UNREAD.iter().find(|(m, _)| *m == name) {
                unread(inv, &name, what, src, out);
            } else if receiver
                .is_some_and(|r| text(r, src).to_ascii_lowercase().contains("services"))
            {
                other(inv, &name, src, out);
            }
        }
    }
}

fn fact(
    kind: FactKind,
    name: &str,
    detail: &str,
    at: (u32, u32),
    link: Option<FactLink>,
    wiring: Wiring,
) -> FrameworkFact {
    FrameworkFact {
        kind,
        name: clip(name),
        detail: clip(detail),
        line: at.0,
        character: at.1,
        link,
        basis: Basis::Convention,
        module: ID,
        group: None,
        wiring: Some(Box::new(wiring)),
    }
}

/// Calls of other modules, and those that register only what the framework
/// has itself.
const ELSEWHERE: &[&str] = &[
    "AddDbContext",
    "AddDbContextPool",
    "AddDbContextFactory",
    "AddPooledDbContextFactory",
    "Configure",
    "AddOptions",
];

/// A call on the services that is not known: it may register what it
/// names, or what is in an assembly that it is given.
fn other(inv: Node<'_>, name: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    if !(name.starts_with("Add") || name.starts_with("TryAdd") || name == "Scan")
        || ELSEWHERE.contains(&name)
    {
        return;
    }
    let given = arguments(inv).map_or("", |a| text(a, src));
    if name == "Scan" || name.contains("Assembl") || given.contains("Assembl") {
        unread(inv, name, "looks for services in an assembly", src, out);
        return;
    }
    let of = type_keys(inv, src);
    if !of.is_empty() {
        let what = format!("{name} is not a call that Sorite knows");
        out.push(fact(
            FactKind::Service,
            name,
            &format!("for {}", of.join(", ")),
            position(inv, src),
            None,
            Wiring::Unread(Unread { what, of }),
        ));
    }
}

fn unread(inv: Node<'_>, name: &str, what: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let words = format!("{name} {what}");
    out.push(fact(
        FactKind::Service,
        name,
        what,
        position(inv, src),
        None,
        Wiring::Unread(Unread::anything(words)),
    ));
}

/// What an expression gives when it is `new X(…)`.
fn created(node: Node<'_>, src: &str) -> Option<String> {
    (node.kind() == "object_creation_expression")
        .then(|| node.child_by_field_name("type"))
        .flatten()
        .map(|t| type_key(text(t, src)))
}

/// The type a factory gives when its body is `new X(…)`.
fn made_by(lambda: Node<'_>, src: &str) -> Option<String> {
    created(lambda.child_by_field_name("body")?, src)
}

/// `services.AddScoped<IOrders, Orders>()`, `AddScoped<Orders>()`,
/// `AddScoped(typeof(IRepo<>), typeof(Repo<>))`, `AddSingleton(new Clock())`.
fn registration(
    inv: Node<'_>,
    method: &str,
    lifetime: Lifetime,
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    let args = arguments(inv);
    let nth = |n: usize| args.and_then(|a| argument(a, n));
    let typeof_key = |n: Option<Node<'_>>| {
        n.filter(|n| n.kind() == "typeof_expression")
            .and_then(|n| n.child_by_field_name("type"))
            .map(|t| type_key(text(t, src)))
    };
    let keyed = method.contains("Keyed");
    let mut types = type_keys(inv, src);
    // `AddHttpClient("name")` registers no type.
    if method == "AddHttpClient" && types.is_empty() {
        return;
    }
    // The service comes first in the arguments when it is not between `<>`,
    // and then the key.
    let mut next = 0;
    if types.is_empty() {
        types.extend(typeof_key(nth(0)));
        next = types.len();
    }
    let key = keyed
        .then(|| nth(next))
        .flatten()
        .map(|k| string_value(k, src).unwrap_or_else(|| text(k, src).to_owned()));
    next += usize::from(keyed);
    let given = nth(next);
    let factory = given.filter(|g| g.kind().contains("lambda"));
    let instance = given.filter(|_| method.contains("Singleton") && factory.is_none());
    if types.is_empty() {
        // An instance whose type is written.
        types.extend(instance.and_then(|i| created(i, src)));
    }
    let Some(service) = types.first().cloned() else {
        return;
    };
    let typed = types.get(1).cloned().or_else(|| typeof_key(given));
    let implementation = match (&typed, factory) {
        (Some(t), _) => Some(t.clone()),
        (None, Some(f)) => made_by(f, src),
        (None, None) => match instance {
            Some(i) => created(i, src),
            None => Some(service.clone()),
        },
    };
    let only_if_none = method.starts_with("TryAdd");
    let word = word(lifetime);
    let mut detail = match &implementation {
        _ if factory.is_some() => format!("{word}, from a factory"),
        Some(i) if *i != service => format!("{word}: {i}"),
        _ => word.to_owned(),
    };
    if let Some(key) = &key {
        detail.push_str(&format!(", key {key}"));
    }
    if only_if_none {
        detail.push_str(", if none is registered yet");
    }
    let link = implementation.as_ref().unwrap_or(&service);
    let link = FactLink::Type {
        name: simple_type_name(link),
    };
    // A hosted service is started and not asked for by its type.
    let services = match method {
        "AddHostedService" => vec!["IHostedService".to_owned()],
        _ => vec![service.clone()],
    };
    out.push(fact(
        FactKind::Service,
        &service,
        &detail,
        position(inv, src),
        Some(link),
        Wiring::Provides(Provided {
            services,
            implementation,
            lifetime: Some(lifetime),
            lifetime_name: word.to_owned(),
            key,
            condition: only_if_none.then(|| "if none is registered yet".to_owned()),
            only_if_none,
            primary: false,
        }),
    ));
}

/// What a parameter asks for, unless the value cannot be a service.
fn asked(parameter: Node<'_>, src: &str) -> Option<Asked> {
    let ty = parameter.child_by_field_name("type")?;
    let plain = [
        "predefined_type",
        "array_type",
        "tuple_type",
        "pointer_type",
    ];
    let inner = match ty.kind() {
        "nullable_type" => last_named(ty)?,
        _ => ty,
    };
    if plain.contains(&inner.kind()) {
        return None;
    }
    let mut service = type_key(text(ty, src));
    let all = service
        .strip_prefix("IEnumerable<")
        .and_then(|s| s.strip_suffix('>'))
        .map(str::to_owned);
    let many = all.is_some();
    service = all.unwrap_or(service);
    let key = attributes(parameter, src)
        .into_iter()
        .find(|(n, _)| n == "FromKeyedServices")
        .and_then(|(_, a)| {
            let written = descendants(a, &["attribute_argument"], 1);
            let value = last_named(*written.first()?)?;
            Some(string_value(value, src).unwrap_or_else(|| text(value, src).to_owned()))
        });
    // A default value stands after `=`. A `?` alone is not enough for a
    // constructor, but for an endpoint it is.
    let endpoint = parameter
        .parent()
        .and_then(|l| l.parent())
        .is_some_and(|p| p.kind().contains("lambda"));
    let optional = text(parameter, src).contains('=') || endpoint && inner.id() != ty.id();
    Some(Asked {
        service,
        key,
        name: name_of(parameter).map_or_else(String::new, |n| text(n, src).to_owned()),
        optional,
        many,
        ..Asked::default()
    })
}

fn parameters(list: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .filter(|c| c.kind() == "parameter")
        .collect()
}

fn ask(
    parameter: Node<'_>,
    consumer: &str,
    how: &str,
    counts: Counts,
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    let Some(found) = asked(parameter, src) else {
        return;
    };
    let service = found.service.clone();
    let detail = format!("{how} {consumer}, parameter {}", found.name);
    out.push(fact(
        FactKind::Injection,
        &service,
        &detail,
        position(parameter, src),
        Some(FactLink::Type {
            name: simple_type_name(&service),
        }),
        Wiring::Asks(Asked {
            consumer: consumer.to_owned(),
            counts,
            ..found
        }),
    ));
}

fn class_asks(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(name) = name_of(class).map(|n| text(n, src).to_owned()) else {
        return;
    };
    let mut cursor = class.walk();
    let children: Vec<Node<'_>> = class.named_children(&mut cursor).collect();
    let mut lists: Vec<Node<'_>> = (children.iter().copied())
        .filter(|c| c.kind() == "parameter_list")
        .collect();
    let members: Vec<Node<'_>> = match class.child_by_field_name("body") {
        Some(body) => {
            let mut cursor = body.walk();
            body.named_children(&mut cursor).collect()
        }
        None => Vec::new(),
    };
    let is_static = |n: Node<'_>| {
        let mut cursor = n.walk();
        n.named_children(&mut cursor)
            .any(|c| c.kind() == "modifier" && text(c, src) == "static")
    };
    for member in &members {
        if member.kind() == "constructor_declaration" && !is_static(*member) {
            lists.extend(member.child_by_field_name("parameters"));
        }
    }
    // Of several constructors the container takes the longest that it can
    // fill. The others are left out.
    let longest = lists
        .iter()
        .copied()
        .max_by_key(|l| (parameters(*l).len(), std::cmp::Reverse(l.start_byte())));
    let constructor = longest.map(parameters).unwrap_or_default();
    let bases = base_names(class, src);
    let controller = super::aspnetcore::is_controller(class, &name, src);
    // Middleware is known by what its constructor takes.
    let middleware = constructor.iter().any(|p| {
        p.child_by_field_name("type")
            .is_some_and(|t| simple_type_name(text(t, src)) == "RequestDelegate")
    });
    let made = controller || middleware || bases.iter().any(|b| MADE.contains(&b.as_str()));
    let counts = match made {
        true => Counts::Always,
        false => Counts::IfConsumerIsProvided,
    };
    for p in constructor {
        ask(p, &name, "constructor of", counts, src, out);
    }
    for method in members.iter().filter(|m| m.kind() == "method_declaration") {
        let method_name = name_of(*method).map_or("", |n| text(n, src));
        let list = method.child_by_field_name("parameters");
        let list = list.map(parameters).unwrap_or_default();
        if middleware && ["Invoke", "InvokeAsync"].contains(&method_name) {
            // The first is the request.
            for p in list.into_iter().skip(1) {
                ask(p, &name, "call of", Counts::Always, src, out);
            }
        } else if controller {
            for p in list.into_iter().filter(|p| from_services(*p, src)) {
                let action = format!("{name}.{method_name}");
                ask(p, &action, "action", Counts::Always, src, out);
            }
        }
    }
    // `[Inject] public IOrders Orders { get; set; }` in a component.
    for property in (members.iter()).filter(|m| m.kind() == "property_declaration") {
        if !attributes(*property, src)
            .iter()
            .any(|(n, _)| n == "Inject")
        {
            continue;
        }
        ask(*property, &name, "property of", Counts::Always, src, out);
    }
}

fn from_services(parameter: Node<'_>, src: &str) -> bool {
    attributes(parameter, src)
        .iter()
        .any(|(n, _)| n == "FromServices" || n == "FromKeyedServices")
}

/// `app.MapGet("/orders", (IOrders orders, int page) => …)`: what is
/// registered comes from the container, the rest from the request.
fn endpoint_asks(inv: Node<'_>, method: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(args) = arguments(inv) else {
        return;
    };
    let route = argument(args, 0).and_then(|a| string_value(a, src));
    let handler = (1..3)
        .filter_map(|n| argument(args, n))
        .find(|a| a.kind().contains("lambda"));
    let (Some(route), Some(handler)) = (route, handler) else {
        return;
    };
    let verb = method.trim_start_matches("Map").to_uppercase();
    let verb = if verb == "METHODS" { "ANY" } else { &verb };
    let list = handler
        .child_by_field_name("parameters")
        .filter(|l| l.kind() == "parameter_list");
    for p in list.map(parameters).unwrap_or_default() {
        let counts = match from_services(p, src) {
            true => Counts::Always,
            false => Counts::IfServiceIsProvided,
        };
        ask(
            p,
            &format!("{verb} {route}"),
            "handler of",
            counts,
            src,
            out,
        );
    }
}

/// `@inject IOrders Orders` in a component or page.
fn razor(input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
    if input.text.len() > super::syntax::MAX_SOURCE {
        return;
    }
    let file = input.file_name();
    let component = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    for (n, line, visible) in super::razor::visible_lines(input.text) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let trimmed = visible.trim_start();
        let Some(rest) = trimmed.strip_prefix("@inject") else {
            continue;
        };
        let rest = rest.trim().trim_end_matches(';').trim_end();
        // The type may have spaces between its arguments.
        let Some((ty, name)) = rest.rsplit_once(char::is_whitespace) else {
            continue;
        };
        let service = type_key(ty);
        let at = visible.len() - trimmed.len();
        out.push(fact(
            FactKind::Injection,
            &service,
            &format!("@inject in {component}"),
            (n, utf16_column(line, at.min(line.len()))),
            Some(FactLink::Type {
                name: simple_type_name(&service),
            }),
            Wiring::Asks(Asked {
                consumer: component.to_owned(),
                service: service.clone(),
                name: name.to_owned(),
                ..Asked::default()
            }),
        ));
    }
}
