//! P4-017: unused code. Unused-code findings in files with conditional
//! compilation or reflection are never confirmed, and the unreferenced
//! declaration scan labels test-only use, keeps re-exported and
//! feature-gated code, honours entry points and the public API, and runs
//! nothing.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::unused_code::{DeclarationUse, ScanState, UnusedTrust};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    // An untrusted folder: the scan runs nothing, so it needs no trust.
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn scan(f: &mut Fixture) -> ide_core::unused_code::UnusedScan {
    f.ide.start_unused_declaration_scan().unwrap();
    assert!(
        f.ide.start_unused_declaration_scan().is_err(),
        "one scan at a time"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        f.ide.poll(Instant::now());
        let s = f.ide.unused_declaration_scan().unwrap();
        if s.state != ScanState::Running {
            return s.clone();
        }
        assert!(Instant::now() < deadline, "the scan did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn unused_findings_in_conditional_or_reflective_files_are_never_confirmed() {
    let f = fixture(&[
        (
            "gated.rs",
            "#[cfg(feature = \"x\")]\nfn only_with_x() {}\nfn helper() {}\n",
        ),
        ("plain.rs", "fn helper() {}\n"),
        (
            "Reflect.cs",
            "class C { private int hidden; void M() { typeof(C).GetField(\"hidden\"); } }\n",
        ),
        ("Plain.cs", "class C { private int hidden; }\n"),
        (
            "Conditional.cs",
            "#if DEBUG\nclass C { private int x; }\n#endif\n",
        ),
        ("dyn.py", "import os\nf = getattr(os, 'sep')\n"),
        ("plain.py", "import os\n"),
        ("lazy.ts", "const m = import(\"./x\");\nlet unused = 1;\n"),
        ("Inject.java", "class A { @Inject private B b; }\n"),
        (
            "guard.cpp",
            "#ifdef WIN32\nstatic int helper() { return 1; }\n#endif\n",
        ),
    ]);
    let trust = |file: &str, source: &str, code: &str| {
        f.ide
            .unused_trust(&f.root.join(file), None, Some(source), Some(code))
    };
    // Conditional compilation and reflection: heuristic, with the reason.
    for (file, source, code) in [
        ("gated.rs", "rustc", "dead_code"),
        ("Reflect.cs", "csharp", "CS0169"),
        ("Conditional.cs", "csharp", "CS0169"),
        ("dyn.py", "Pyright", "reportUnusedImport"),
        ("lazy.ts", "typescript", "6133"),
        ("Inject.java", "Java", "570425421"),
        ("guard.cpp", "clang", "-Wunused-function"),
    ] {
        assert!(
            matches!(trust(file, source, code), Some(UnusedTrust::Dynamic(_))),
            "{file}: {:?}",
            trust(file, source, code)
        );
    }
    let Some(UnusedTrust::Dynamic(why)) = trust("gated.rs", "rustc", "dead_code") else {
        unreachable!()
    };
    assert!(why.contains("conditional compilation"), "{why}");
    // Plain files: what the compiler saw is all there is.
    assert_eq!(
        trust("plain.rs", "rustc", "dead_code"),
        Some(UnusedTrust::Compiled)
    );
    assert_eq!(
        trust("Plain.cs", "csharp", "CS0169"),
        Some(UnusedTrust::Compiled)
    );
    assert_eq!(
        trust("plain.py", "Pyright", "reportUnusedImport"),
        Some(UnusedTrust::Compiled)
    );
    // Other findings are not unused-code findings.
    assert_eq!(trust("plain.rs", "rustc", "E0308"), None);
    assert_eq!(trust("plain.rs", "clippy", "dead_code"), None);
    // A file that cannot be read is not trusted either.
    assert!(matches!(
        trust("missing.rs", "rustc", "dead_code"),
        Some(UnusedTrust::Dynamic(_))
    ));
    // The open text wins over the file.
    assert_eq!(
        f.ide.unused_trust(
            &f.root.join("gated.rs"),
            Some("fn helper() {}\n"),
            Some("rustc"),
            Some("dead_code"),
        ),
        Some(UnusedTrust::Compiled)
    );
}

#[test]
fn the_scan_labels_test_only_use_and_keeps_reexported_and_gated_code() {
    let mut f = fixture(&[
        (
            "src/lib.rs",
            "pub mod inner;\npub use inner::reexported;\n\npub fn used_here() {}\npub fn orphan_fn() {}\npub fn only_tested() {}\nfn private_helper() {}\n\n#[cfg(feature = \"x\")]\npub fn gated_fn() {}\n#[cfg(feature = \"x\")]\nfn caller() { gated_fn(); used_here(); }\n\npub fn entry_hook() {}\n",
        ),
        ("src/inner.rs", "pub fn reexported() {}\n"),
        ("src/main.rs", "fn main() { shop::used_here(); }\n"),
        ("tests/it.rs", "#[test]\nfn t() { shop::only_tested(); }\n"),
        ("api/surface.rs", "pub fn api_only() {}\n"),
        (
            "app/view.py",
            "def render_page():\n    pass\n\ndef unused_view():\n    pass\n",
        ),
        ("app/urls.py", "from app.view import render_page\n"),
        (
            "config/routes.json",
            "{ \"handler\": \"named_in_config\" }\n",
        ),
        ("src/handlers.rs", "pub fn named_in_config() {}\n"),
        (
            ".sorite/inspections.toml",
            "[unused]\nentry_points = [\"entry_hook\"]\npublic_api = [\"api/**\"]\n",
        ),
    ]);
    let s = scan(&mut f);
    assert_eq!(s.state, ScanState::Done, "{s:?}");
    assert_eq!(s.truncated, None);
    let got: Vec<(&str, DeclarationUse)> = s
        .findings
        .iter()
        .map(|d| (d.name.as_str(), d.usage))
        .collect();
    assert!(
        got.contains(&("orphan_fn", DeclarationUse::Unreferenced)),
        "{got:?}"
    );
    assert!(
        got.contains(&("only_tested", DeclarationUse::TestsOnly)),
        "{got:?}"
    );
    assert!(
        got.contains(&("unused_view", DeclarationUse::Unreferenced)),
        "{got:?}"
    );
    for kept in [
        "used_here",
        "reexported",
        "gated_fn",
        "main",
        "entry_hook",
        "api_only",
        "render_page",
        "named_in_config",
        // Private declarations are the compiler's to report.
        "private_helper",
        // Tests are entry points of the test runner.
        "t",
    ] {
        assert!(
            !got.iter().any(|(n, _)| *n == kept),
            "{kept} is used or out of scope: {got:?}"
        );
    }
    // The scan forgets when asked.
    f.ide.clear_unused_declaration_scan();
    assert!(f.ide.unused_declaration_scan().is_none());
}

#[test]
fn a_scan_can_be_cancelled_and_needs_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    assert!(ide.start_unused_declaration_scan().is_err());
    let mut f = fixture(&[("src/lib.rs", "pub fn a_fn() {}\n")]);
    f.ide.start_unused_declaration_scan().unwrap();
    f.ide.cancel_unused_declaration_scan();
    assert_eq!(
        f.ide.unused_declaration_scan().unwrap().state,
        ScanState::Cancelled
    );
    // A new scan may start after a cancelled one.
    let s = scan(&mut f);
    assert_eq!(s.state, ScanState::Done);
}
