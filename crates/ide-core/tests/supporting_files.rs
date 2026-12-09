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
