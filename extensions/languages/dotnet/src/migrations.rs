//! Migrations of Entity Framework Core (P4E-015): what the source says
//! about contexts, migrations and the model of the last one, and how its
//! own tool, `dotnet ef`, is called.
//!
//! The model is read from the snapshot that the tool writes beside the
//! migrations. It is C# source, so nothing has to run for it.

use std::path::{Path, PathBuf};

use ide_language_api::migrations::{
    Answer, Context, FileRead, MAX_STEPS, MigrationPart, MigrationProvider, Operation, Plan,
    Printed, Risk, Step, Target, Tool,
};
use ide_language_api::provider::Invocation;
use tree_sitter::{Node, Parser, Tree};

use crate::frameworks::syntax::{
    attribute_string, attributes, base_names, call, last_named, name_of, string_value, text,
};
use crate::providers::{dotnet_env, read_small};

mod model;
#[cfg(test)]
mod tests;

/// Snapshots of large models are longer than other source.
const MAX_SOURCE: usize = 16 * 1024 * 1024;

/// Migrations through `dotnet ef`.
pub struct EfMigrations;

fn parse(text: &str) -> Option<Tree> {
    if text.len() > MAX_SOURCE {
        return None;
    }
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_c_sharp::LANGUAGE.into();
    parser.set_language(&language).ok()?;
    parser.parse(text, None)
}

/// A call in a chain (`b.Property<int>("Id").IsRequired()`).
struct Call<'t> {
    name: String,
    node: Node<'t>,
    args: Option<Node<'t>>,
}

/// The calls of a statement, the first one first, and what they start
/// from. Empty for anything else.
fn chain<'t>(mut node: Node<'t>, src: &str) -> (Option<Node<'t>>, Vec<Call<'t>>) {
    let mut out = Vec::new();
    while node.kind() == "invocation_expression" {
        let Some((name, _, receiver)) = call(node, src) else {
            break;
        };
        let args = node.child_by_field_name("arguments");
        out.push(Call { name, node, args });
        match receiver {
            Some(r) => node = r,
            None => {
                out.reverse();
                return (None, out);
            }
        }
    }
    out.reverse();
    (Some(node), out)
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// The arguments of a call: the name that is written, and the value.
fn args<'t>(call: &Call<'t>, src: &str) -> Vec<(Option<String>, Node<'t>)> {
    (call.args.into_iter().flat_map(children))
        .filter(|a| a.kind() == "argument")
        .filter_map(|a| {
            let name = (a.child_by_field_name("name"))
                .or_else(|| a.named_child(0).filter(|c| c.kind() == "name_colon"))
                .map(|n| text(n, src).trim_end_matches(':').trim().to_owned());
            Some((name, last_named(a)?))
        })
        .collect()
}

/// A text among the arguments, by its name or else its place.
fn said(all: &[(Option<String>, Node<'_>)], name: &str, at: usize, src: &str) -> Option<String> {
    let found = (all.iter())
        .find(|(n, _)| n.as_deref() == Some(name))
        .or_else(|| all.get(at).filter(|(n, _)| n.is_none()))?;
    string_value(found.1, src)
}

/// The statements of a block, also those in an `if` or a loop.
fn statements<'t>(block: Node<'t>, out: &mut Vec<Node<'t>>) {
    for node in children(block) {
        match node.kind() {
            "expression_statement" => out.push(node),
            "block" | "if_statement" | "else_clause" | "for_statement" | "foreach_statement"
            | "using_statement" | "try_statement" => statements(node, out),
            _ => {}
        }
        if out.len() >= MAX_STEPS * 4 {
            return;
        }
    }
}

/// Every class with the namespace that it is in.
fn classes<'t>(node: Node<'t>, space: &str, src: &str, out: &mut Vec<(Node<'t>, String)>) {
    // A namespace without braces holds for what follows it.
    let mut space = space.to_owned();
    for child in children(node) {
        let under = |inner: &str| match space.as_str() {
            "" => inner.to_owned(),
            outer => format!("{outer}.{inner}"),
        };
        match child.kind() {
            "file_scoped_namespace_declaration" => {
                if let Some(name) = name_of(child) {
                    space = under(text(name, src));
                }
                classes(child, &space.clone(), src, out);
            }
            "namespace_declaration" => {
                let inner = name_of(child).map_or(space.clone(), |n| under(text(n, src)));
                if let Some(body) = child.child_by_field_name("body") {
                    classes(body, &inner, src, out);
                }
            }
            "class_declaration" => {
                out.push((child, space.clone()));
                if let (Some(name), Some(body)) =
                    (name_of(child), child.child_by_field_name("body"))
                {
                    // A type within a type, as the tool writes it.
                    let inner = under(text(name, src));
                    classes(body, &inner, src, out);
                }
            }
            _ => {}
        }
    }
}

/// The context that `[DbContext(typeof(X))]` names.
fn of_context(class: Node<'_>, src: &str) -> Option<String> {
    let (_, attr) = (attributes(class, src).into_iter()).find(|(n, _)| n == "DbContext")?;
    let written = text(attr, src);
    let inner = written.split_once("typeof(")?.1;
    let name = inner[..inner.find(')')?].trim();
    Some(ide_language_api::migrations::short(name).to_owned())
}

fn line(node: Node<'_>) -> u32 {
    node.start_position().row as u32
}

fn read(src: &str) -> FileRead {
    let mut out = FileRead::default();
    // The second file of a migration holds the whole model as it was then.
    // Only what is before it is of use, with the braces that it opens.
    let cut = src.find("void BuildTargetModel(").map(|end| {
        let open = src[..end].matches('{').count();
        let shut = src[..end].matches('}').count();
        let ends = "}".repeat(open.saturating_sub(shut).min(16));
        format!("{}void Cut() {{}} {ends}", &src[..end])
    });
    let src = cut.as_deref().unwrap_or(src);
    let Some(tree) = parse(src) else {
        return out;
    };
    let mut all = Vec::new();
    classes(tree.root_node(), "", src, &mut all);
    for (class, space) in all {
        let Some(name_node) = name_of(class) else {
            continue;
        };
        let name = text(name_node, src).to_owned();
        let bases = base_names(class, src);
        let is = |what: &[&str]| bases.iter().any(|b| what.contains(&b.as_str()));
        let id = (attributes(class, src).into_iter())
            .find(|(n, _)| n == "Migration")
            .and_then(|(_, a)| attribute_string(a, src))
            .map(|(id, _)| id);
        if is(crate::frameworks::efcore::CONTEXT_BASES) {
            let full_name = match space.as_str() {
                "" => name.clone(),
                space => format!("{space}.{name}"),
            };
            out.contexts.push(Context {
                name,
                full_name,
                line: line(name_node),
            });
        } else if is(&["Migration"]) || id.is_some() {
            out.migrations.push(MigrationPart {
                steps: steps(class, src),
                type_name: name,
                id,
                context: of_context(class, src),
                line: line(name_node),
            });
        } else if is(&["ModelSnapshot"]) {
            if let Some(context) = of_context(class, src) {
                out.models.push(model::read(class, context, src));
            }
        } else if let Some(made) = factory(class, src) {
            out.factories.push(made);
        }
    }
    out
}

/// The context that a design-time factory makes.
fn factory(class: Node<'_>, src: &str) -> Option<String> {
    let bases = (children(class).into_iter()).find(|c| c.kind() == "base_list")?;
    let written = text(bases, src);
    let inner = written.split_once("IDesignTimeDbContextFactory<")?.1;
    let name = inner[..inner.find('>')?].trim();
    Some(ide_language_api::migrations::short(name).to_owned())
}

fn method<'t>(class: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    (children(class.child_by_field_name("body")?).into_iter())
        .filter(|m| m.kind() == "method_declaration")
        .find(|m| name_of(*m).is_some_and(|n| text(n, src) == name))
}

/// What `Up` does, when this part of the class has it.
fn steps(class: Node<'_>, src: &str) -> Option<Vec<Step>> {
    let up = method(class, "Up", src)?;
    let builder = (up.child_by_field_name("parameters"))
        .and_then(|p| children(p).into_iter().next())
        .and_then(name_of)
        .map_or("migrationBuilder", |n| text(n, src));
    let mut found = Vec::new();
    if let Some(body) = up.child_by_field_name("body") {
        statements(body, &mut found);
    }
    let mut out = Vec::new();
    for statement in found {
        let Some(expr) = statement.named_child(0) else {
            continue;
        };
        let (from, calls) = chain(expr, src);
        let ours = from.is_some_and(|f| text(f, src) == builder);
        let (text, risk) = match calls.first() {
            Some(first) if ours => step(first, src),
            _ => {
                let what = text(expr, src).lines().next().unwrap_or("").trim();
                (format!("Run {}", clip(what)), Risk::Unknown)
            }
        };
        out.push(Step {
            text,
            risk,
            line: line(statement),
        });
        if out.len() == MAX_STEPS {
            break;
        }
    }
    Some(out)
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(100) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// A step in words. The names of the arguments are those of
/// `MigrationBuilder`, and the tool writes them.
fn step(call: &Call<'_>, src: &str) -> (String, Risk) {
    let all = args(call, src);
    let say = |name: &str, at| said(&all, name, at, src).unwrap_or_else(|| "?".into());
    // Every overload has the name first, and then the table.
    let name = || say("name", 0);
    let table = |at| {
        let schema = said(&all, "schema", usize::MAX, src);
        let table = say("table", at);
        schema.map_or(table.clone(), |s| format!("{s}.{table}"))
    };
    let whole = || {
        let schema = said(&all, "schema", usize::MAX, src);
        schema.map_or(name(), |s| format!("{s}.{}", name()))
    };
    match call.name.as_str() {
        "CreateTable" => (format!("Create table {}", whole()), Risk::None),
        "DropTable" => (format!("Remove table {}", whole()), Risk::Loses),
        "RenameTable" => (
            format!(
                "Rename table {} to {}",
                whole(),
                said(&all, "newName", usize::MAX, src).unwrap_or_else(|| "?".into())
            ),
            Risk::None,
        ),
        "AlterTable" => (format!("Change table {}", whole()), Risk::None),
        "AddColumn" => (format!("Add column {}.{}", table(1), name()), Risk::None),
        "DropColumn" => (
            format!("Remove column {}.{}", table(1), name()),
            Risk::Loses,
        ),
        "AlterColumn" => (
            format!("Change column {}.{}", table(1), name()),
            Risk::CanLose,
        ),
        "RenameColumn" => (
            format!(
                "Rename column {}.{} to {}",
                table(1),
                name(),
                say("newName", 2)
            ),
            Risk::None,
        ),
        "CreateIndex" => (
            format!("Create index {} on {}", name(), table(1)),
            Risk::None,
        ),
        "DropIndex" => (format!("Remove index {}", name()), Risk::None),
        "RenameIndex" => (
            format!("Rename index {} to {}", name(), say("newName", 1)),
            Risk::None,
        ),
        "AddPrimaryKey" | "AddUniqueConstraint" => {
            (format!("Add key {} to {}", name(), table(1)), Risk::None)
        }
        "DropPrimaryKey" | "DropUniqueConstraint" => (
            format!("Remove key {} from {}", name(), table(1)),
            Risk::None,
        ),
        "AddForeignKey" => (
            format!("Add foreign key {} to {}", name(), table(1)),
            Risk::None,
        ),
        "DropForeignKey" => (
            format!("Remove foreign key {} from {}", name(), table(1)),
            Risk::None,
        ),
        "AddCheckConstraint" => (format!("Add check {} to {}", name(), table(1)), Risk::None),
        "DropCheckConstraint" => (
            format!("Remove check {} from {}", name(), table(1)),
            Risk::None,
        ),
        "EnsureSchema" => (format!("Create schema {}", name()), Risk::None),
        "DropSchema" => (format!("Remove schema {}", name()), Risk::Loses),
        "CreateSequence" => (format!("Create sequence {}", whole()), Risk::None),
        "DropSequence" => (format!("Remove sequence {}", whole()), Risk::Loses),
        "AlterSequence" | "RenameSequence" | "RestartSequence" => {
            (format!("Change sequence {}", whole()), Risk::None)
        }
        "AlterDatabase" => ("Change settings of the database".into(), Risk::None),
        "InsertData" => (format!("Insert rows into {}", table(0)), Risk::None),
        "UpdateData" => (format!("Change rows of {}", table(0)), Risk::CanLose),
        "DeleteData" => (format!("Remove rows from {}", table(0)), Risk::Loses),
        "Sql" => {
            let written = said(&all, "sql", 0, src).unwrap_or_default();
            let first = written.lines().map(str::trim).find(|l| !l.is_empty());
            (
                match first {
                    Some(first) => format!("Run SQL: {}", clip(first)),
                    None => "Run SQL".into(),
                },
                Risk::Unknown,
            )
        }
        other => (format!("Run {other}"), Risk::Unknown),
    }
}

// ---- the tool --------------------------------------------------------------

fn major(version: &str) -> Option<u32> {
    version.split('.').next()?.trim().parse().ok()
}

/// `to` from the folder `from`, both relative to one folder.
fn relative(from: &Path, to: &Path) -> String {
    let (from, to): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = from[same..].iter().map(|_| "..".to_owned());
    let down = (to[same..].iter()).map(|c| c.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

impl MigrationProvider for EfMigrations {
    fn framework(&self) -> &'static str {
        crate::frameworks::efcore::ID
    }

    fn name(&self) -> &'static str {
        "Entity Framework Core"
    }

    fn extension(&self) -> &'static str {
        "cs"
    }

    fn can_say(&self, text: &str) -> bool {
        (["DbContext", "Migration", "ModelSnapshot"].iter()).any(|w| text.contains(w))
    }

    fn read(&self, text: &str) -> FileRead {
        read(text)
    }

    fn check_name(&self, name: &str) -> Result<(), String> {
        let mut chars = name.chars();
        let first = chars.next().ok_or("Give the migration a name.")?;
        if !(first.is_alphabetic() || first == '_')
            || !chars.all(|c| c.is_alphanumeric() || c == '_')
        {
            return Err(
                "A name has letters, digits and _, and does not begin with a digit.".into(),
            );
        }
        if name.len() > 100 {
            return Err("The name is too long.".into());
        }
        if name == "Migration" {
            return Err("The tool does not take this name.".into());
        }
        Ok(())
    }

    fn tool(&self, folders: &[PathBuf], home: Option<&Path>) -> Option<Tool> {
        for folder in folders {
            for manifest in [".config/dotnet-tools.json", "dotnet-tools.json"] {
                let path = folder.join(manifest);
                let Some(text) = read_small(&path, 256 * 1024) else {
                    continue;
                };
                let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let tools = json.get("tools").and_then(|t| t.as_object());
                let ours = (tools.into_iter().flatten())
                    .find(|(name, _)| name.eq_ignore_ascii_case("dotnet-ef"));
                if let Some((_, tool)) = ours {
                    let version = tool.get("version").and_then(|v| v.as_str());
                    return Some(Tool {
                        version: version.map(str::to_owned),
                        manifest: Some(path),
                        folder: None,
                    });
                }
                if json.get("isRoot").and_then(|r| r.as_bool()) == Some(true) {
                    break;
                }
            }
        }
        let folder = home?.join(".dotnet").join("tools");
        let versions = std::fs::read_dir(folder.join(".store/dotnet-ef"))
            .ok()?
            .flatten()
            .take(64);
        let newest = versions
            .filter_map(|e| e.file_name().into_string().ok())
            .max_by_key(|v| {
                (v.split(['.', '-']))
                    .map(|n| n.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            })?;
        Some(Tool {
            version: Some(newest),
            manifest: None,
            folder: Some(folder),
        })
    }

    fn install(&self) -> &'static str {
        "dotnet tool install --global dotnet-ef"
    }

    fn outer_files(&self) -> &'static [&'static str] {
        &[
            "Directory.Build.props",
            "Directory.Build.targets",
            "Directory.Packages.props",
            "Directory.Build.rsp",
            "global.json",
            "nuget.config",
            "NuGet.config",
            "NuGet.Config",
            ".editorconfig",
            ".globalconfig",
            "dotnet-tools.json",
            ".config/dotnet-tools.json",
        ]
    }

    fn skipped_folders(&self) -> &'static [&'static str] {
        &[
            ".git",
            ".hg",
            ".svn",
            ".vs",
            ".idea",
            "node_modules",
            "bin",
            "obj",
            "TestResults",
        ]
    }

    fn plan(&self, target: &Target, operation: &Operation) -> Result<Plan, String> {
        let tool = target.tool.version.as_deref();
        let newest = [target.version.as_deref(), tool];
        let least = |wanted: u32, what: &str| match (newest.into_iter().flatten())
            .filter_map(major)
            .find(|have| *have < wanted)
        {
            Some(have) => Err(format!(
                "{what} needs Entity Framework Core {wanted}, and its tool too. This is {have}."
            )),
            None => Ok(()),
        };
        let cwd = target
            .startup
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let run = |args: Vec<String>| {
            let mut env = dotnet_env();
            // Otherwise a compiler keeps running for some minutes.
            env.insert("UseSharedCompilation".into(), "false".into());
            if let Some(name) = &target.environment {
                for key in ["ASPNETCORE_ENVIRONMENT", "DOTNET_ENVIRONMENT"] {
                    env.insert(key.into(), name.clone());
                }
            }
            Invocation {
                program: "dotnet".into(),
                args,
                cwd: cwd.clone(),
                env,
            }
        };
        let words = |list: &[&str]| -> Vec<String> { list.iter().map(|w| (*w).into()).collect() };
        let mut notes = Vec::new();
        let mut reads_database = false;
        let mut args = match operation {
            Operation::Add { name } => {
                self.check_name(name)?;
                words(&["ef", "migrations", "add", name, "--json"])
            }
            Operation::Remove => {
                reads_database = true;
                notes.push(
                    "The tool looks in the database of the program whether the migration was applied, and stops when it was."
                        .into(),
                );
                words(&["ef", "migrations", "remove", "--json"])
            }
            Operation::Pending => {
                least(8, "This question")?;
                words(&["ef", "migrations", "has-pending-model-changes"])
            }
            Operation::Script {
                from,
                to,
                any_state,
            } => {
                let mut args = words(&["ef", "migrations", "script"]);
                // The tool takes the first as the beginning, so it cannot
                // be left out when there is an end.
                if from.is_some() || to.is_some() {
                    args.push(from.clone().unwrap_or_else(|| "0".into()));
                }
                args.extend(to.clone());
                if *any_state {
                    args.push("--idempotent".into());
                }
                args
            }
            Operation::Bundle { to } => {
                least(6, "A program with the migrations")?;
                let mut args = words(&["ef", "migrations", "bundle", "--force", "--output"]);
                args.push(to.to_string_lossy().into_owned());
                args
            }
            Operation::Describe => words(&["ef", "dbcontext", "info", "--json"]),
        };
        args.extend([
            "--project".into(),
            relative(&cwd, &target.project),
            "--startup-project".into(),
            relative(&cwd, &target.startup),
            "--context".into(),
            target.context.clone(),
        ]);
        if let Some(framework) = &target.framework {
            args.extend(["--framework".into(), framework.clone()]);
        }
        args.extend(words(&["--prefix-output", "--no-color"]));
        let restore = words(&["restore", &relative(&cwd, &target.startup)]);
        if let (Some(of), Some(tool)) = (target.version.as_deref().and_then(major), tool)
            && let Some(tool) = major(tool)
            && tool < of
        {
            notes.push(format!(
                "The tool is version {tool}, and the project uses {of}. It can refuse."
            ));
        }
        let startup = target.startup.file_stem().unwrap_or_default();
        Ok(Plan {
            steps: vec![run(restore), run(args)],
            runs: format!(
                "the build of {0}, and what {0} does when it starts",
                startup.to_string_lossy()
            ),
            network: true,
            reads_database,
            notes,
        })
    }

    fn answer(&self, operation: &Operation, printed: &Printed<'_>) -> Result<Answer, String> {
        // Every line of the tool says what it is, in nine characters. What
        // MSBuild says comes without.
        let of = |kind: &str| -> Vec<&str> {
            (printed.out.lines())
                .filter_map(|l| l.strip_prefix(kind))
                .map(|l| l.get(9 - kind.len()..).unwrap_or(""))
                .collect()
        };
        let errors = of("error:");
        if *operation == Operation::Pending
            && (errors.iter()).any(|e| e.starts_with("Changes have been made to the model"))
        {
            return Ok(Answer::Pending(true));
        }
        if !printed.success {
            return Err(why(&errors, printed));
        }
        let data = of("data:").join("\n");
        Ok(match operation {
            Operation::Add { .. } | Operation::Remove | Operation::Bundle { .. } => Answer::Done,
            Operation::Pending => Answer::Pending(false),
            Operation::Script { .. } => Answer::Script(data.trim_start_matches('\n').to_owned()),
            Operation::Describe => {
                let json = serde_json::from_str::<serde_json::Map<_, _>>(&data)
                    .map_err(|_| "The tool's answer could not be read.")?;
                let labels = [
                    ("providerName", "Provider"),
                    ("databaseName", "Database"),
                    ("dataSource", "Server or file"),
                    ("options", "Options"),
                ];
                let said = labels.iter().filter_map(|(key, label)| {
                    let value = json.get(*key)?.as_str()?;
                    (!value.is_empty() && value != "None")
                        .then(|| ((*label).to_owned(), value.to_owned()))
                });
                Answer::Described(said.collect())
            }
        })
    }
}

/// Why the tool stopped: in its own words, or else what the build said.
fn why(errors: &[&str], printed: &Printed<'_>) -> String {
    const SHOWN: usize = 8;
    if !errors.is_empty() {
        return errors
            .iter()
            .take(SHOWN)
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
    }
    let mut seen: Vec<&str> = Vec::new();
    for said in printed
        .out
        .lines()
        .chain(printed.err.iter().map(String::as_str))
        .filter(|l| l.contains(": error ") || l.contains("error:"))
    {
        if !seen.contains(&said) && seen.len() < SHOWN {
            seen.push(said);
        }
    }
    match (seen.is_empty(), printed.err.last()) {
        (false, _) => seen.join("\n"),
        (true, Some(last)) => last.clone(),
        (true, None) => "The tool stopped without saying why.".into(),
    }
}
