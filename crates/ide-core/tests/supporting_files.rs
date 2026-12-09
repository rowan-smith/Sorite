//! Supporting files (Phase 3 task 013): data, configuration and
//! documentation formats work without any language server, toolchain or AI.

use std::fs;
use std::path::Path;

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn new_ide(config: &Path, settings: &str) -> Ide {
    fs::create_dir_all(config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())))
}

fn language(ide: &mut Ide, path: &Path) -> String {
    let id = ide.open_file(path).unwrap();
    ide.document(id).unwrap().language.as_str().to_owned()
}

#[test]
fn supporting_files_are_detected_by_name_convention_override_and_content() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join(".vscode")).unwrap();
    fs::create_dir_all(root.join("bin")).unwrap();
    let files: &[(&str, &str)] = &[
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
        ("Cargo.lock", "version = 4\n"),
        ("package.json", "{}\n"),
        ("tsconfig.json", "{ // c\n}\n"),
        (".vscode/settings.json", "{}\n"),
        ("ci.yml", "on: push\n"),
        ("README.md", "# x\n"),
        (".gitignore", "target/\n"),
        (".editorconfig", "root = true\n"),
        ("yarn.lock", "# yarn lockfile v1\n"),
        ("bin/tool", "#!/usr/bin/env node\nconsole.log(1)\n"),
        ("data", "{\"a\": 1}\n"),
        ("deploy.conf", "a = 1\n"),
        ("notes", "hello\n"),
    ];
    for (name, text) in files {
        fs::write(root.join(name), text).unwrap();
    }
    let mut ide = new_ide(
        &dir.path().join("config"),
        "[files.associations]\n\"*.conf\" = \"toml\"\n\"data\" = \"yaml\"\n",
    );
    ide.open_workspace(&root).unwrap();
    let expect = [
        ("Cargo.toml", "toml"),
        ("Cargo.lock", "toml"),
        ("package.json", "json"),
        ("tsconfig.json", "jsonc"),
        (".vscode/settings.json", "jsonc"),
        ("ci.yml", "yaml"),
        ("README.md", "markdown"),
        (".gitignore", "gitignore"),
        (".editorconfig", "editorconfig"),
        ("yarn.lock", "yarnlock"),
        ("bin/tool", "javascript"),
        // The explicit association wins over the JSON content.
        ("data", "yaml"),
        ("deploy.conf", "toml"),
        ("notes", "plaintext"),
    ];
    for (name, want) in expect {
        assert_eq!(language(&mut ide, &root.join(name)), want, "{name}");
    }
}

fn settle(ide: &mut Ide) {
    for _ in 0..50 {
        assert!(ide.wait_for_syntax(std::time::Duration::from_secs(10)));
        let _ = ide.poll(std::time::Instant::now());
        if !ide.has_pending_syntax() {
            break;
        }
    }
    assert!(ide.wait_for_syntax(std::time::Duration::from_secs(10)));
}

/// Replace a char range (ASCII fixtures: bytes are chars).
fn replace(
    ide: &mut Ide,
    id: ide_core::documents::DocumentId,
    range: std::ops::Range<usize>,
    text: &str,
) {
    use ide_core::text::{EditCommand, Selection};
    ide.set_selection(
        id,
        Selection {
            anchor: range.start,
            head: range.end,
        },
    );
    if text.is_empty() {
        ide.edit(id, EditCommand::Backspace);
    } else {
        ide.edit(id, EditCommand::Insert(text.to_owned()));
    }
}

fn problems(ide: &Ide, id: ide_core::documents::DocumentId) -> Vec<(String, Option<String>)> {
    ide.document(id)
        .unwrap()
        .diagnostics
        .iter()
        .map(|d| (d.message.clone(), d.code.clone()))
        .collect()
}

#[test]
fn structured_files_get_diagnostics_outline_and_folds_without_a_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), "{\n  \"name\": \"x\",\n  \"name\": \"y\",\n  // c\n  \"scripts\": {\n    \"build\": \"tsc\"\n  }\n}\n").unwrap();
    fs::write(
        root.join("tsconfig.json"),
        "{\n  // fine here\n  \"compilerOptions\": {\"strict\": true,},\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("ci.yml"),
        "on: push\njobs:\n  build:\n    runs-on: x\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"a\"\nname = \"b\"\n",
    )
    .unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();

    let json = ide.open_file(&root.join("package.json")).unwrap();
    let tsconfig = ide.open_file(&root.join("tsconfig.json")).unwrap();
    let yaml = ide.open_file(&root.join("ci.yml")).unwrap();
    let toml = ide.open_file(&root.join("Cargo.toml")).unwrap();
    settle(&mut ide);
    assert_eq!(
        problems(&ide, json),
        [
            (
                "Comments are not allowed in JSON (use JSON with Comments for this file)"
                    .to_owned(),
                Some("comment".to_owned())
            ),
            (
                "Duplicate key `name`".to_owned(),
                Some("duplicate-key".to_owned())
            ),
        ]
    );
    assert!(
        problems(&ide, tsconfig).is_empty(),
        "{:?}",
        problems(&ide, tsconfig)
    );
    assert!(problems(&ide, yaml).is_empty());
    let toml_problems = problems(&ide, toml);
    assert_eq!(toml_problems.len(), 1);
    assert_eq!(toml_problems[0].1.as_deref(), Some("syntax"));
    assert_eq!(
        ide.document(json).unwrap().diagnostics[0].source.as_deref(),
        Some("json")
    );

    // Outline and folding come from the analysis.
    ide.request_outline(yaml).unwrap();
    let outline = ide.outline(yaml).expect("answered at once");
    let names: Vec<_> = outline
        .entries
        .iter()
        .map(|e| (e.depth, e.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [(0, "on"), (0, "jobs"), (1, "build"), (2, "runs-on")]
    );
    ide.request_folds(json).unwrap();
    let folds: Vec<_> = ide
        .folds(json)
        .unwrap()
        .folds
        .iter()
        .map(|f| (f.start_line, f.end_line))
        .collect();
    assert_eq!(folds, [(0, 6), (4, 5)]);

    // Fixing the text clears the problems; nothing stale survives.
    let doc = ide.document(json).unwrap();
    let text = doc.text.text();
    let start = text.find("  \"name\": \"y\",\n").unwrap();
    let end = text.find("  \"scripts\"").unwrap();
    replace(&mut ide, json, start..end, "");
    settle(&mut ide);
    assert!(
        problems(&ide, json).is_empty(),
        "{:?}",
        problems(&ide, json)
    );
    // A request before the analysis is ready is answered when it arrives.
    replace(&mut ide, yaml, 0..0, "name: ci\n");
    ide.request_outline(yaml).unwrap();
    settle(&mut ide);
    let outline = ide
        .outline(yaml)
        .expect("answered when the analysis arrived");
    assert_eq!(outline.entries[0].name, "name");
}
