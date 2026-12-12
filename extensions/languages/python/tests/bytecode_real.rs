//! Phase 3 025: Python bytecode listings from a real interpreter. Needs
//! Python 3.8 or later as `python3` (or `PYTHON`) on PATH. Opt-in:
//! `cargo test -p ide-lang-python --test bytecode_real -- --ignored`.

use std::path::Path;
use std::process::Command;

use ide_artifacts::{Limits, ListingOutput, MappingTarget};
use ide_lang_python::bytecode::{SCRIPT, read};

fn python() -> String {
    std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())
}

const MODULE: &str = "import sentinel_never_imported\nopen(\"SENTINEL\", \"w\").write(\"ran\")\n\n\ndef total(items):\n    s = 0\n    for i in items:\n        s += i * 2\n    return s\n";

fn listing(file: &Path, cwd: &Path) -> String {
    let output = Command::new(python())
        .args(["-I", "-S", "-B", "-c", SCRIPT])
        .arg(file)
        .current_dir(cwd)
        .output()
        .expect("python runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "requires Python 3 on PATH"]
fn source_and_pyc_list_the_same_code_and_nothing_runs() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("shop.py");
    std::fs::write(&source, MODULE).unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let from_source = listing(&source, &work);
    // A .pyc of the same interpreter.
    let pyc = dir.path().join("shop.pyc");
    let status = Command::new(python())
        .args(["-I", "-c", "import py_compile, sys; py_compile.compile(sys.argv[1], cfile=sys.argv[2], doraise=True)"])
        .arg(&source)
        .arg(&pyc)
        .status()
        .unwrap();
    assert!(status.success());
    let from_pyc = listing(&pyc, &work);
    let body = |t: &str| t.lines().skip(1).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(body(&from_source), body(&from_pyc));
    // Nothing was imported or run, and no cache was written.
    for folder in [dir.path(), work.as_path()] {
        let names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|n| n == "SENTINEL" || n == "__pycache__"),
            "{names:?}"
        );
    }
    // `s += i * 2` (line 8) is mapped from its instructions.
    let (inspection, document) = read(
        ListingOutput {
            text: from_source,
            truncated: false,
            title: "shop.py".into(),
            facts: Vec::new(),
        },
        &Limits::default(),
    );
    assert!(inspection.symbols.iter().any(|s| s.name == "total"));
    assert!(document.mappings.iter().any(|m| matches!(
        &m.target,
        MappingTarget::Source { path, line: 8 } if Path::new(path) == source
    )));
}
