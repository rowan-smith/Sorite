//! Refactoring operations against real language servers (P4-014): rename
//! of a public symbol across three projects in each ecosystem whose server
//! supports it, the catalogue's code-action operations with known expected
//! output, file moves with reference updates, and operations a server
//! cannot perform refused without asking it.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --features testing --test
//! refactoring_real -- --ignored --test-threads=1`. Needs rust-analyzer
//! and cargo; csharp-ls and the .NET SDK (`DOTNET_ROOT`); Pyright
//! (`pyright-langserver`); typescript-language-server with a TypeScript 5
//! package (`SORITE_TS5`, a folder holding `node_modules/typescript`, as
//! TypeScript 7 has no `tsserver.js`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::refactoring::RefactorOp as O;
use ide_core::text::Selection;
use ide_core::transaction::{ChangeKind, EditProposal};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("w");
        let config = dir.path().join("config");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&config).unwrap();
        // Proposals name real paths. The temporary folder is a link on macOS
        // and may be a short name on Windows.
        let root = ide_core::workspace::canonicalize(&root).unwrap();
        Self {
            _dir: dir,
            root,
            config,
        }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn ide(&self) -> Ide {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&self.config)));
        ide.open_workspace(&self.root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "project discovery", 60, |ide, _| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        ide
    }
}

fn wait(
    ide: &mut Ide,
    what: &str,
    secs: u64,
    mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool,
) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut all = Vec::new();
    loop {
        let events = ide.poll(Instant::now());
        all.extend(events.iter().cloned());
        if done(ide, &events) {
            return all;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn open(ide: &mut Ide, path: &Path) -> DocumentId {
    let doc = ide.open_file(path).unwrap();
    wait(ide, "the server", 240, |ide, _| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(doc).semantic
        {
            panic!("the server failed: {message}");
        }
        matches!(
            ide.language_status(doc).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    doc
}

/// Select `needle` (the `nth` occurrence, from 0) in `doc`.
fn select(ide: &mut Ide, doc: DocumentId, needle: &str, nth: usize) {
    let d = ide.document(doc).unwrap();
    let text = d.text.text();
    let byte = text.match_indices(needle).nth(nth).expect("needle").0;
    let start = d.text.byte_to_char(byte);
    ide.set_selection(doc, Selection::new(start, start + needle.chars().count()));
}

fn review(events: &[IdeEvent]) -> Option<EditProposal> {
    events.iter().find_map(|e| match e {
        IdeEvent::Review(p) => Some((**p).clone()),
        _ => None,
    })
}

fn notices(events: &[IdeEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(format!("{n:?}")),
            _ => None,
        })
        .collect()
}

/// Run `op` at `needle` until the server proposes something (servers
/// still indexing answer with nothing at first); returns the proposal.
fn propose(ide: &mut Ide, doc: DocumentId, needle: &str, op: O) -> EditProposal {
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut last = Vec::new();
    loop {
        assert!(
            Instant::now() < deadline,
            "{op:?} proposed nothing: {last:?}"
        );
        ide.close_code_actions();
        select(ide, doc, needle, 0);
        if let Err(e) = ide.refactor(doc, op) {
            last = vec![e];
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let mut got = None;
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            let events = ide.poll(Instant::now());
            if let Some(p) = review(&events) {
                got = Some(p);
                break;
            }
            let n = notices(&events);
            if !n.is_empty() {
                last = n;
                break;
            }
            if let Some(menu) = ide.code_actions() {
                // Several matched: take the first runnable one.
                last = menu
                    .iter()
                    .map(|a| format!("{} ({:?})", a.title, a.disabled))
                    .collect();
                if let Some(i) = menu.iter().position(|a| a.disabled.is_none()) {
                    let events = ide.choose_code_action(i).unwrap_or_default();
                    if let Some(p) = review(&events) {
                        got = Some(p);
                        break;
                    }
                    continue;
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        if let Some(p) = got {
            assert_eq!(p.kind, ChangeKind::Semantic, "{p:?}");
            return p;
        }
        idle(ide, 1000);
    }
}

/// Wait `ms`, reading the server meanwhile (it says when it is ready).
fn idle(ide: &mut Ide, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Rename the symbol at `needle` to `new_name`; retried while the server
/// indexes.
fn rename(ide: &mut Ide, doc: DocumentId, needle: &str, new_name: &str) -> EditProposal {
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut last: Vec<String> = Vec::new();
    loop {
        assert!(
            Instant::now() < deadline,
            "the rename proposed nothing: {last:?}"
        );
        ide.cancel_rename();
        select(ide, doc, needle, 0);
        if let Err(e) = ide.refactor(doc, O::RenameSymbol) {
            last = vec![e];
            idle(ide, 500);
            continue;
        }
        let ready = Instant::now() + Duration::from_secs(10);
        while ide.rename_target().is_none() && Instant::now() < ready {
            let n = notices(&ide.poll(Instant::now()));
            if !n.is_empty() {
                last = n;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        if ide.rename_target().is_none() {
            idle(ide, 1000);
            continue;
        }
        if let Err(e) = ide.rename(new_name) {
            last = vec![e];
            idle(ide, 1000);
            continue;
        }
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            let events = ide.poll(Instant::now());
            if let Some(p) = review(&events) {
                return p;
            }
            let n = notices(&events);
            if !n.is_empty() {
                last = n;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Files a proposal edits, relative to `root`, sorted.
fn files(ide: &Ide, p: &EditProposal, root: &Path) -> Vec<String> {
    let mut out: Vec<String> = p
        .changes
        .iter()
        .filter(|c| !c.edits.is_empty())
        .filter_map(|c| match &c.target {
            ide_core::transaction::ChangeTarget::Document { id, .. } => {
                ide.document(*id).map(|d| {
                    d.path
                        .strip_prefix(root)
                        .unwrap_or(&d.path)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
            }
            ide_core::transaction::ChangeTarget::File { path, .. } => Some(
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/"),
            ),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

fn new_texts(p: &EditProposal) -> String {
    p.changes
        .iter()
        .flat_map(|c| c.edits.iter().map(|e| e.new_text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Apply through the P4-013 engine (into the buffers) and return the
/// text of `path` after it.
fn apply(ide: &mut Ide, p: EditProposal) {
    ide.open_refactoring(p).unwrap();
    ide.apply_refactoring(&[]).unwrap();
}

fn buffer(ide: &mut Ide, path: &Path) -> String {
    let doc = ide.open_file(path).unwrap();
    ide.document(doc).unwrap().text.text()
}

// ---- Rust ----------------------------------------------------------------

/// The P4-027 checkpoint case: a rename asked for as soon as rust-analyzer
/// runs, with only the defining file open. Before contract 3.29 it proposed
/// the definition alone; now it is refused while the server indexes, and
/// the first rename proposed covers every crate.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_rename_while_indexing_is_refused_never_partial() {
    let f = Fixture::new();
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"app\"]\nresolver = \"2\"\n",
    );
    let package = |name: &str, deps: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{deps}"
        )
    };
    f.write("core/Cargo.toml", &package("core", ""));
    f.write(
        "core/src/lib.rs",
        "pub fn total(price: i32) -> i32 {\n    price * 2\n}\n\npub fn twice() -> i32 {\n    total(1) * 2\n}\n",
    );
    f.write(
        "app/Cargo.toml",
        &package("app", "core = { path = \"../core\" }\n"),
    );
    f.write(
        "app/src/main.rs",
        "fn main() {\n    println!(\"{}\", core::total(3));\n}\n",
    );
    let mut ide = f.ide();
    let lib = open(&mut ide, &f.root.join("core/src/lib.rs"));
    // Running is not ready: rust-analyzer has not said it is quiescent.
    let first = ide.document_readiness(lib).expect("running");
    assert!(
        matches!(first.state, ide_core::languages::lsp::Readiness::Loading(_)),
        "{first:?}"
    );
    select(&mut ide, lib, "total", 0);
    let refused = ide.refactor(lib, O::RenameSymbol).unwrap_err();
    assert!(refused.contains("Cannot rename yet"), "{refused}");
    // Retried until it is ready; the first proposal is complete.
    let p = rename(&mut ide, lib, "total", "grand_total");
    assert_eq!(
        files(&ide, &p, &f.root),
        ["app/src/main.rs", "core/src/lib.rs"]
    );
    assert_eq!(p.changes.iter().map(|c| c.edits.len()).sum::<usize>(), 3);
}

#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_refactorings_across_three_crates() {
    let f = Fixture::new();
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"mid\", \"app\"]\nresolver = \"2\"\n",
    );
    let package = |name: &str, deps: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{deps}"
        )
    };
    f.write("core/Cargo.toml", &package("core", ""));
    f.write(
        "core/src/lib.rs",
        "pub mod util;\n\n/// Net price with VAT.\npub fn größe_total(price: i32, qty: i32) -> i32 {\n    let sub = price * qty;\n    sub + price * 2\n}\n",
    );
    f.write("core/src/util.rs", "pub fn helper() -> i32 {\n    1\n}\n");
    f.write(
        "mid/Cargo.toml",
        &package("mid", "core = { path = \"../core\" }\n"),
    );
    f.write(
        "mid/src/lib.rs",
        "pub fn twice() -> i32 {\n    core::größe_total(1, 2) * 2\n}\n",
    );
    f.write(
        "app/Cargo.toml",
        &package(
            "app",
            "core = { path = \"../core\" }\nmid = { path = \"../mid\" }\n",
        ),
    );
    f.write(
        "app/src/main.rs",
        "fn main() {\n    println!(\"{} {}\", core::größe_total(3, 4), mid::twice());\n}\n",
    );
    let mut ide = f.ide();
    let lib = open(&mut ide, &f.root.join("core/src/lib.rs"));
    // Open the users so the server answers for them at once.
    open(&mut ide, &f.root.join("mid/src/lib.rs"));
    open(&mut ide, &f.root.join("app/src/main.rs"));

    // Rename a public, non-ASCII function across the three crates.
    let p = rename(&mut ide, lib, "größe_total", "maß_total");
    assert_eq!(
        files(&ide, &p, &f.root),
        ["app/src/main.rs", "core/src/lib.rs", "mid/src/lib.rs"]
    );
    apply(&mut ide, p);
    assert!(buffer(&mut ide, &f.root.join("mid/src/lib.rs")).contains("core::maß_total(1, 2)"));
    assert!(buffer(&mut ide, &f.root.join("app/src/main.rs")).contains("core::maß_total(3, 4)"));

    // Extract variable, constant and function; inline.
    let p = propose(&mut ide, lib, "price * 2", O::ExtractVariable);
    assert!(new_texts(&p).contains("let"), "{}", new_texts(&p));
    let p = propose(&mut ide, lib, "price * 2", O::ExtractFunction);
    assert!(new_texts(&p).contains("fn"), "{}", new_texts(&p));
    let p = propose(&mut ide, lib, "price * 2", O::ExtractConstant);
    assert!(new_texts(&p).contains("const"), "{}", new_texts(&p));
    let p = propose(&mut ide, lib, "sub", O::Inline);
    assert!(new_texts(&p).contains("price * qty"), "{}", new_texts(&p));

    // Unsupported: refused by the table, nothing asked.
    let change = ide.refactor_availability(lib, O::ChangeSignature);
    assert!(
        change
            .disabled
            .unwrap()
            .contains("no change-signature assist")
    );

    // Moving a module file updates its `mod` declaration.
    let from = f.root.join("core/src/util.rs");
    let to = f.root.join("core/src/helpers.rs");
    let deadline = Instant::now() + Duration::from_secs(60);
    while ide.file_move_availability(&from).is_err() {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            ide.file_move_availability(&from)
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(100));
    }
    ide.move_with_references(&from, &to).unwrap();
    let events = wait(&mut ide, "the move", 60, |_, events| {
        review(events).is_some() || !notices(events).is_empty()
    });
    let p = review(&events).unwrap_or_else(|| panic!("{:?}", notices(&events)));
    assert!(new_texts(&p).contains("helpers"), "{p:?}");
    apply(&mut ide, p);
    wait(&mut ide, "the file to move", 30, |_, _| {
        to.exists() && !from.exists()
    });
    assert!(buffer(&mut ide, &f.root.join("core/src/lib.rs")).starts_with("pub mod helpers;"));
}

// ---- C# ------------------------------------------------------------------

fn dotnet(root: &Path, args: &[&str]) {
    let status = std::process::Command::new("dotnet")
        .args(args)
        .current_dir(root)
        .status()
        .expect("dotnet on PATH");
    assert!(status.success(), "dotnet {args:?}");
}

#[test]
#[ignore = "requires the .NET SDK and csharp-ls"]
fn csharp_ls_refactorings_across_three_projects() {
    csharp_refactorings(false);
}

/// ADR 0108 stage 1: the experimental server, unmodified.
#[test]
#[ignore = "requires the .NET SDK and roslyn-language-server"]
fn roslyn_language_server_refactorings_across_three_projects() {
    csharp_refactorings(true);
}

/// Choose `index` inside the one group `op` finds at `needle`.
fn from_group(ide: &mut Ide, doc: DocumentId, needle: &str, op: O, index: usize) -> EditProposal {
    ide.close_code_actions();
    select(ide, doc, needle, 0);
    ide.refactor(doc, op).unwrap();
    wait(ide, "the group", 60, |ide, _| {
        ide.code_action_group().is_some()
    });
    ide.choose_code_action(index).unwrap();
    let events = wait(ide, "the inner action", 60, |_, e| review(e).is_some());
    review(&events).unwrap()
}

/// Open the first Fix All at `needle`, fix the solution, and return the
/// scopes it offered.
fn fix_all_scopes(ide: &mut Ide, doc: DocumentId, needle: &str) -> Vec<String> {
    ide.close_code_actions();
    select(ide, doc, needle, 0);
    ide.request_code_actions(doc).unwrap();
    wait(ide, "the actions", 60, |ide, _| {
        ide.code_actions().is_some()
    });
    let menu = ide.code_actions().unwrap();
    let all = menu
        .iter()
        .position(|a| a.title.starts_with("Fix All"))
        .unwrap_or_else(|| panic!("{menu:?}"));
    ide.choose_code_action(all).unwrap();
    let scopes: Vec<String> = ide
        .code_actions()
        .unwrap()
        .into_iter()
        .map(|a| a.title)
        .collect();
    ide.choose_code_action(scopes.len() - 1).unwrap();
    let events = wait(ide, "the fix", 60, |_, e| review(e).is_some());
    assert!(!review(&events).unwrap().changes.is_empty());
    scopes
}

fn csharp_refactorings(roslyn: bool) {
    let f = Fixture::new();
    let project = |refs: &[&str]| {
        let items: String = refs
            .iter()
            .map(|r| format!("<ProjectReference Include=\"../{r}/{r}.csproj\" />"))
            .collect();
        format!(
            "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><OutputType>Library</OutputType></PropertyGroup><ItemGroup>{items}</ItemGroup></Project>\n"
        )
    };
    f.write("Core/Core.csproj", &project(&[]));
    f.write(
        "Core/Calc.cs",
        "namespace Core;\n\npublic static class Calc\n{\n    public static int Total(int price, int qty)\n    {\n        var sub = price * qty;\n        return sub + price * 2;\n    }\n}\n",
    );
    f.write("Mid/Mid.csproj", &project(&["Core"]));
    f.write(
        "Mid/Twice.cs",
        "namespace Mid;\n\npublic static class Twice\n{\n    public static int Of() => Core.Calc.Total(1, 2) * 2;\n}\n",
    );
    f.write("App/App.csproj", &project(&["Core", "Mid"]));
    f.write(
        "App/Program.cs",
        "namespace App;\n\npublic static class Program\n{\n    public static int Run() => Core.Calc.Total(3, 4) + Mid.Twice.Of();\n}\n",
    );
    dotnet(&f.root, &["new", "sln", "-n", "Shop", "--format", "sln"]);
    dotnet(
        &f.root,
        &[
            "sln",
            "Shop.sln",
            "add",
            "Core/Core.csproj",
            "Mid/Mid.csproj",
            "App/App.csproj",
        ],
    );
    dotnet(&f.root, &["restore", "Shop.sln"]);
    let mut ide = f.ide();
    if roslyn {
        ide.set_experimental_server("sorite.csharp/roslyn", true)
            .unwrap();
    }
    let calc = open(&mut ide, &f.root.join("Core/Calc.cs"));

    let p = rename(&mut ide, calc, "Total", "GrandTotal");
    assert_eq!(
        files(&ide, &p, &f.root),
        ["App/Program.cs", "Core/Calc.cs", "Mid/Twice.cs"]
    );
    apply(&mut ide, p);
    assert!(buffer(&mut ide, &f.root.join("Mid/Twice.cs")).contains("Core.Calc.GrandTotal(1, 2)"));
    assert!(
        buffer(&mut ide, &f.root.join("App/Program.cs")).contains("Core.Calc.GrandTotal(3, 4)")
    );

    if roslyn {
        // Behind a menu: the actions inside, each reviewed (P4-035).
        let p = from_group(&mut ide, calc, "price * 2", O::ExtractVariable, 0);
        assert!(new_texts(&p).contains("= price * 2;"), "{}", new_texts(&p));
        let p = from_group(&mut ide, calc, "2", O::ExtractConstant, 0);
        assert!(new_texts(&p).contains("const int"), "{}", new_texts(&p));
        // The call sites of the other projects change with it.
        ide.close_code_actions();
        select(&mut ide, calc, "price * 2", 0);
        ide.refactor(calc, O::IntroduceParameter).unwrap();
        wait(&mut ide, "the parameter actions", 60, |ide, _| {
            ide.code_actions().is_some()
        });
        let menu = ide.code_actions().unwrap();
        assert!(menu.iter().all(|a| a.opens), "{menu:?}");
        ide.choose_code_action(0).unwrap();
        assert!(ide.code_actions().unwrap()[0].title.contains("call sites"));
        ide.choose_code_action(0).unwrap();
        let events = wait(&mut ide, "the parameter", 60, |_, e| review(e).is_some());
        let p = review(&events).unwrap();
        assert_eq!(
            files(&ide, &p, &f.root),
            ["App/Program.cs", "Core/Calc.cs", "Mid/Twice.cs"]
        );
        // The fix for one place, in every scope.
        let fixes = fix_all_scopes(&mut ide, calc, "price * 2");
        assert_eq!(
            fixes,
            [
                "In this member",
                "In this type",
                "In this file",
                "In this project",
                "In the whole solution"
            ]
        );
    } else {
        let p = propose(&mut ide, calc, "price * 2", O::ExtractVariable);
        assert!(new_texts(&p).contains("price * 2"), "{}", new_texts(&p));
    }
    let p = propose(&mut ide, calc, "sub + price * 2", O::ExtractFunction);
    assert!(new_texts(&p).contains("int"), "{}", new_texts(&p));
    let p = propose(&mut ide, calc, "sub", O::Inline);
    assert!(new_texts(&p).contains("price * qty"), "{}", new_texts(&p));

    let moved = ide.file_move_availability(&f.root.join("Core/Calc.cs"));
    assert!(
        moved
            .unwrap_err()
            .contains("No running language server updates references")
    );
    let change = ide.refactor_availability(calc, O::ChangeSignature);
    let why = change.disabled.unwrap();
    assert!(why.contains(if roslyn { "does not offer" } else { "dialog" }));
}

// ---- Python --------------------------------------------------------------

#[test]
#[ignore = "requires pyright-langserver on PATH"]
fn pyright_renames_across_three_packages() {
    let f = Fixture::new();
    f.write(
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1\"\n",
    );
    f.write("core/__init__.py", "");
    f.write(
        "core/pricing.py",
        "def total(price, qty):\n    sub = price * qty\n    return sub + price * 2\n",
    );
    f.write("mid/__init__.py", "");
    f.write(
        "mid/twice.py",
        "from core.pricing import total\n\n\ndef twice():\n    return total(1, 2) * 2\n",
    );
    f.write("app/__init__.py", "");
    f.write(
        "app/main.py",
        "from core.pricing import total\nfrom mid.twice import twice\n\nprint(total(3, 4), twice())\n",
    );
    let mut ide = f.ide();
    let pricing = open(&mut ide, &f.root.join("core/pricing.py"));
    let p = rename(&mut ide, pricing, "total", "grand_total");
    assert_eq!(
        files(&ide, &p, &f.root),
        ["app/main.py", "core/pricing.py", "mid/twice.py"]
    );
    apply(&mut ide, p);
    let twice = buffer(&mut ide, &f.root.join("mid/twice.py"));
    assert!(
        twice.contains("import grand_total") && twice.contains("grand_total(1, 2)"),
        "{twice}"
    );

    // Pyright has no refactoring code actions: refused by the table.
    let extract = ide.refactor_availability(pricing, O::ExtractVariable);
    assert!(
        extract
            .disabled
            .unwrap()
            .contains("no refactoring code actions")
    );
}

// ---- TypeScript ----------------------------------------------------------

#[test]
#[ignore = "requires typescript-language-server and SORITE_TS5"]
fn typescript_refactorings_across_three_packages() {
    let ts5 = PathBuf::from(std::env::var("SORITE_TS5").expect("SORITE_TS5"));
    let f = Fixture::new();
    f.write(
        "package.json",
        "{\"name\":\"shop\",\"version\":\"1.0.0\",\"private\":true}\n",
    );
    f.write(
        "tsconfig.json",
        "{\"compilerOptions\":{\"strict\":true,\"module\":\"esnext\",\"target\":\"es2022\",\"moduleResolution\":\"bundler\"},\"include\":[\"packages\"]}\n",
    );
    f.write(
        "packages/core/src/pricing.ts",
        "export function total(price: number, qty: number): number {\n    const sub = price * qty;\n    return sub + price * 2;\n}\n",
    );
    f.write("packages/core/src/util.ts", "export const one = 1;\n");
    f.write(
        "packages/mid/src/twice.ts",
        "import { total } from \"../../core/src/pricing\";\nimport { one } from \"../../core/src/util\";\n\nexport const twice = (): number => total(1, 2) * 2 + one;\n",
    );
    f.write(
        "packages/app/src/main.ts",
        "import { total } from \"../../core/src/pricing\";\nimport { twice } from \"../../mid/src/twice\";\n\nconsole.log(total(3, 4), twice());\n",
    );
    install_typescript(&f.root, &ts5);
    let mut ide = f.ide();
    let pricing = open(&mut ide, &f.root.join("packages/core/src/pricing.ts"));
    open(&mut ide, &f.root.join("packages/mid/src/twice.ts"));
    open(&mut ide, &f.root.join("packages/app/src/main.ts"));

    let p = rename(&mut ide, pricing, "total", "grandTotal");
    assert_eq!(
        files(&ide, &p, &f.root),
        [
            "packages/app/src/main.ts",
            "packages/core/src/pricing.ts",
            "packages/mid/src/twice.ts"
        ]
    );
    apply(&mut ide, p);
    assert!(
        buffer(&mut ide, &f.root.join("packages/mid/src/twice.ts")).contains("grandTotal(1, 2)")
    );

    // Refactorings run the allowlisted `_typescript.applyRefactoring`
    // command; the edit comes back for review.
    let p = propose(&mut ide, pricing, "price * 2", O::ExtractVariable);
    assert!(new_texts(&p).contains("const"), "{}", new_texts(&p));
    let p = propose(&mut ide, pricing, "sub + price * 2", O::ExtractFunction);
    assert!(new_texts(&p).contains("function"), "{}", new_texts(&p));

    // Moving a module updates the imports of it.
    let from = f.root.join("packages/core/src/util.ts");
    let to = f.root.join("packages/core/src/constants.ts");
    let deadline = Instant::now() + Duration::from_secs(60);
    while ide.file_move_availability(&from).is_err() {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            ide.file_move_availability(&from)
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(100));
    }
    ide.move_with_references(&from, &to).unwrap();
    let events = wait(&mut ide, "the move", 60, |_, events| {
        review(events).is_some() || !notices(events).is_empty()
    });
    let p = review(&events).unwrap_or_else(|| panic!("{:?}", notices(&events)));
    assert!(new_texts(&p).contains("core/src/constants"), "{p:?}");
}

// ---- Readiness of Pyright, TypeScript and clangd (P4-034 checkpoint) -----
//
// Each server answered a references request sent just after the defining
// file opened with nothing, and the full list a moment later (probes on
// the development VM: Pyright 1.1.414, typescript-language-server 6.1 with
// TypeScript 5, clangd 22.1). The first rename Sorite proposes must cover
// every user, never only the files read so far; where the server can never
// see the project (no tsconfig, no compile database), it is refused.

const USERS: usize = 120;
/// clangd renames at most 50 files.
const CPP_USERS: usize = 45;

/// The first rename proposed right after opening covers every user, and
/// the refusals before it say why.
fn first_rename_is_complete(
    ide: &mut Ide,
    doc: DocumentId,
    needle: &str,
    new_name: &str,
    users: usize,
) {
    select(ide, doc, needle, 0);
    if let Err(refused) = ide.refactor(doc, O::RenameSymbol) {
        assert!(refused.contains("Cannot rename yet"), "{refused}");
    }
    ide.cancel_rename();
    let p = rename(ide, doc, needle, new_name);
    let changed = p.changes.iter().filter(|c| !c.edits.is_empty()).count();
    assert_eq!(changed, users + 1, "a partial plan: {changed} files");
}

/// Never ready: refused for as long as the test looks (a test-only bound;
/// Sorite itself never waits for readiness).
fn stays_refused(ide: &mut Ide, doc: DocumentId, needle: &str) {
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        ide.cancel_rename();
        select(ide, doc, needle, 0);
        let refused = ide.refactor(doc, O::RenameSymbol).unwrap_err();
        assert!(refused.contains("Cannot rename yet"), "{refused}");
        idle(ide, 500);
    }
}

#[test]
#[ignore = "requires pyright-langserver on PATH"]
fn pyright_first_rename_after_opening_is_complete() {
    let f = Fixture::new();
    f.write(
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1\"\n",
    );
    f.write("shop/__init__.py", "");
    f.write("shop/core.py", "def helper(x):\n    return x\n");
    for i in 0..USERS {
        f.write(
            &format!("shop/m{i}.py"),
            &format!("from shop.core import helper\n\n\ndef use{i}():\n    return helper({i})\n"),
        );
    }
    let mut ide = f.ide();
    let core = open(&mut ide, &f.root.join("shop/core.py"));
    first_rename_is_complete(&mut ide, core, "helper", "assist", USERS);
}

/// The project's own TypeScript: a link to the one in `ts5`, or a copy on
/// Windows, where links need a privilege.
fn install_typescript(root: &Path, ts5: &Path) {
    let from = ts5.join("node_modules/typescript");
    let to = root.join("node_modules/typescript");
    fs::create_dir_all(root.join("node_modules")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&from, &to).unwrap();
    #[cfg(not(unix))]
    copy_folder(&from, &to);
}

#[cfg(not(unix))]
fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn typescript_fixture(f: &Fixture, tsconfig: bool) {
    let ts5 = PathBuf::from(std::env::var("SORITE_TS5").expect("SORITE_TS5"));
    f.write(
        "package.json",
        "{\"name\":\"shop\",\"version\":\"1.0.0\",\"private\":true}\n",
    );
    if tsconfig {
        f.write(
            "tsconfig.json",
            "{\"compilerOptions\":{\"strict\":true,\"module\":\"esnext\",\"target\":\"es2022\",\"moduleResolution\":\"bundler\"},\"include\":[\"src\"]}\n",
        );
    }
    f.write(
        "src/core.ts",
        "export function helper(x: number): number {\n    return x;\n}\n",
    );
    for i in 0..USERS {
        f.write(
            &format!("src/m{i}.ts"),
            &format!("import {{ helper }} from \"./core\";\nexport const use{i} = (): number => helper({i});\n"),
        );
    }
    install_typescript(&f.root, &ts5);
}

#[test]
#[ignore = "requires typescript-language-server and SORITE_TS5"]
fn typescript_first_rename_after_opening_is_complete() {
    let f = Fixture::new();
    typescript_fixture(&f, true);
    let mut ide = f.ide();
    let core = open(&mut ide, &f.root.join("src/core.ts"));
    first_rename_is_complete(&mut ide, core, "helper", "assist", USERS);
}

/// Two projects under one server: the second is loaded only when its first
/// file opens, long after the server said that it was ready.
#[test]
#[ignore = "requires typescript-language-server and SORITE_TS5"]
fn typescript_second_project_first_rename_is_complete_or_refused() {
    let f = Fixture::new();
    let ts5 = PathBuf::from(std::env::var("SORITE_TS5").expect("SORITE_TS5"));
    f.write(
        "package.json",
        "{\"name\":\"shop\",\"version\":\"1.0.0\",\"private\":true}\n",
    );
    for project in ["one", "two"] {
        f.write(
            &format!("{project}/tsconfig.json"),
            "{\"compilerOptions\":{\"strict\":true,\"module\":\"esnext\",\"target\":\"es2022\",\"moduleResolution\":\"bundler\"},\"include\":[\"src\"]}\n",
        );
        f.write(
            &format!("{project}/src/core.ts"),
            "export function helper(x: number): number {\n    return x;\n}\n",
        );
        for i in 0..USERS {
            f.write(
                &format!("{project}/src/m{i}.ts"),
                &format!("import {{ helper }} from \"./core\";\nexport const use{i} = (): number => helper({i});\n"),
            );
        }
    }
    install_typescript(&f.root, &ts5);
    let mut ide = f.ide();
    let one = open(&mut ide, &f.root.join("one/src/core.ts"));
    first_rename_is_complete(&mut ide, one, "helper", "assist", USERS);
    let two = open(&mut ide, &f.root.join("two/src/core.ts"));
    first_rename_is_complete(&mut ide, two, "helper", "assist", USERS);
}

#[test]
#[ignore = "requires typescript-language-server and SORITE_TS5"]
fn typescript_without_a_project_is_refused() {
    let f = Fixture::new();
    typescript_fixture(&f, false);
    let mut ide = f.ide();
    let core = open(&mut ide, &f.root.join("src/core.ts"));
    stays_refused(&mut ide, core, "helper");
}

/// Two programs with a compile database each: clangd reads and indexes the
/// second when its first file opens, long after it said it was ready.
#[test]
#[ignore = "requires clangd on PATH"]
fn clangd_second_database_first_rename_is_complete_or_refused() {
    let f = Fixture::new();
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(shop CXX)\n",
    );
    for program in ["one", "two"] {
        let root = f.root.join(program);
        let mut commands = Vec::new();
        // Entries of files that are gone: reading the second database then
        // takes clangd long enough to answer before it reports its run.
        let gone = if program == "two" { 80_000 } else { 0 };
        for i in 0..gone {
            let rel = format!("gone/g{i}.cpp");
            commands.push(serde_json::json!({
                "directory": root.display().to_string(),
                "file": root.join(&rel).display().to_string(),
                "arguments": ["clang++", "-c", rel],
            }));
        }
        let mut add = |rel: String, text: String| {
            f.write(&format!("{program}/{rel}"), &text);
            commands.push(serde_json::json!({
                "directory": root.display().to_string(),
                "file": root.join(&rel).display().to_string(),
                "arguments": ["clang++", "-c", rel],
            }));
        };
        add(
            "core.cpp".into(),
            format!("int help_{program}(int x) {{ return x; }}\n"),
        );
        for i in 0..CPP_USERS {
            add(
                format!("m{i}.cpp"),
                format!(
                    "int help_{program}(int x);\nint use_{program}{i}() {{ return help_{program}({i}); }}\n"
                ),
            );
        }
        f.write(
            &format!("{program}/compile_commands.json"),
            &serde_json::to_string(&commands).unwrap(),
        );
    }
    let mut ide = f.ide();
    let one = open(&mut ide, &f.root.join("one/core.cpp"));
    first_rename_is_complete(&mut ide, one, "help_one", "assist_one", CPP_USERS);
    let two = open(&mut ide, &f.root.join("two/core.cpp"));
    first_rename_is_complete(&mut ide, two, "help_two", "assist_two", CPP_USERS);
}

fn clangd_fixture(f: &Fixture, database: bool) {
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(shop CXX)\n",
    );
    f.write("src/core.cpp", "int helper(int x) { return x; }\n");
    let mut entries = vec![("src/core.cpp".to_string())];
    for i in 0..CPP_USERS {
        let rel = format!("src/m{i}.cpp");
        f.write(
            &rel,
            &format!("int helper(int x);\nint use{i}() {{ return helper({i}); }}\n"),
        );
        entries.push(rel);
    }
    if database {
        let root = f.root.display().to_string();
        let commands: Vec<serde_json::Value> = entries
            .iter()
            .map(|rel| {
                serde_json::json!({
                    "directory": root,
                    "file": f.root.join(rel).display().to_string(),
                    "arguments": ["clang++", "-c", rel],
                })
            })
            .collect();
        f.write(
            "compile_commands.json",
            &serde_json::to_string(&commands).unwrap(),
        );
    }
}

#[test]
#[ignore = "requires clangd on PATH"]
fn clangd_first_rename_after_opening_is_complete() {
    let f = Fixture::new();
    clangd_fixture(&f, true);
    let mut ide = f.ide();
    let core = open(&mut ide, &f.root.join("src/core.cpp"));
    first_rename_is_complete(&mut ide, core, "helper", "assist", CPP_USERS);
}

#[test]
#[ignore = "requires clangd on PATH"]
fn clangd_without_a_compile_database_is_refused() {
    let f = Fixture::new();
    clangd_fixture(&f, false);
    let mut ide = f.ide();
    let core = open(&mut ide, &f.root.join("src/core.cpp"));
    stays_refused(&mut ide, core, "helper");
}
