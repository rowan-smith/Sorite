//! The bundled schemas against real files of this repository: no false
//! problems on valid files, real problems on broken ones, and completion
//! where the task asks for it (GitHub Actions).

use std::path::{Path, PathBuf};

use ide_languages::structured::schema::{
    SchemaLimits, SchemaSet, property_completions, validate, value_completions,
};
use ide_languages::structured::{Format, Limits, Segment, analyze};
use ide_schemas::bundled;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn set(id: &str) -> SchemaSet {
    let b = bundled::find(id).unwrap();
    SchemaSet::single(b.base_url(), (*b.value()).clone())
}

fn problems(id: &str, format: Format, text: &str) -> Vec<String> {
    let a = analyze(format, text, Limits::default());
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    validate(&a, &set(id), SchemaLimits::default())
        .into_iter()
        .filter(|p| p.code == "schema")
        .map(|p| {
            let at: String = text
                .chars()
                .skip(p.range.start)
                .take(p.range.end - p.range.start)
                .collect();
            format!("{at}: {}", p.message)
        })
        .collect()
}

fn file(rel: &str) -> String {
    std::fs::read_to_string(repo().join(rel)).unwrap()
}

#[test]
fn repository_files_validate_cleanly() {
    let mut checked = 0;
    for entry in std::fs::read_dir(repo().join(".github/workflows")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "yml") {
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(
                problems("github-workflow", Format::Yaml, &text),
                Vec::<String>::new(),
                "{}",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
    for rel in [
        "Cargo.toml",
        "crates/ide-core/Cargo.toml",
        "crates/ide-schemas/Cargo.toml",
        "apps/desktop-web/src-tauri/Cargo.toml",
    ] {
        assert_eq!(
            problems("cargo", Format::Toml, &file(rel)),
            Vec::<String>::new(),
            "{rel}"
        );
    }
    assert_eq!(
        problems(
            "package",
            Format::Json,
            &file("apps/desktop-web/package.json")
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(
            "tsconfig",
            Format::Jsonc,
            &file("apps/desktop-web/tsconfig.json")
        ),
        Vec::<String>::new()
    );
    // Every bundled manifest (format 4) and every older-format manifest
    // the extension crate keeps as a corpus.
    let mut manifests = Vec::new();
    for entry in std::fs::read_dir(repo().join("extensions")).unwrap() {
        manifests.push(entry.unwrap().path().join("extension.toml"));
    }
    for corpus in ["corpus", "corpus4"] {
        let dir = repo().join("crates/ide-extensions/tests").join(corpus);
        for entry in std::fs::read_dir(dir).unwrap() {
            manifests.push(entry.unwrap().path());
        }
    }
    assert!(manifests.len() >= 26);
    for path in manifests {
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            problems("sorite-extension", Format::Toml, &text),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
    }
}

#[test]
fn broken_files_get_real_problems() {
    let workflow =
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    stepz:\n      - run: echo\n";
    let got = problems("github-workflow", Format::Yaml, workflow);
    assert!(got.iter().any(|p| p.contains("stepz")), "{got:?}");
    let cargo = "[package]\nname = \"x\"\nedition = \"2019\"\n";
    let got = problems("cargo", Format::Toml, cargo);
    assert!(got.iter().any(|p| p.starts_with("\"2019\"")), "{got:?}");
    let package = "{\"name\": \"x\", \"version\": 1}";
    let got = problems("package", Format::Json, package);
    assert!(got.iter().any(|p| p.starts_with("1:")), "{got:?}");
    let tsconfig = "{\n  // comment\n  \"compilerOptions\": {\"strict\": \"yes\"},\n}";
    let got = problems("tsconfig", Format::Jsonc, tsconfig);
    assert!(got.iter().any(|p| p.starts_with("\"yes\"")), "{got:?}");
    let compose = "services:\n  web:\n    image: nginx\n    ports: 80\n";
    assert!(!problems("compose", Format::Yaml, compose).is_empty());
    let service = "apiVersion: v1\nkind: Service\nmetadata:\n  name: x\nspec:\n  ports: 80\n  selectorz: {}\n";
    let got = problems("kubernetes-service", Format::Yaml, service);
    assert!(!got.is_empty(), "{got:?}");
    // Manifest format 4: `engine` is replaced, permissions come from the
    // table, format 4 fields are refused in older formats.
    let v4 = "manifest_version = 4\nid = \"acme.go\"\nname = \"Go\"\nversion = \"1.0.0\"\npermissions = [{ name = \"shell\", reason = \"x\" }]\n[host]\napi = \"^0.1\"\n";
    let got = problems("sorite-extension", Format::Toml, v4);
    assert!(got.iter().any(|p| p.starts_with("\"shell\"")), "{got:?}");
    let engine = v4
        .replace("[host]\napi", "engine")
        .replace("\"shell\"", "\"vcs.read\"");
    assert!(!problems("sorite-extension", Format::Toml, &engine).is_empty());
    let v3 = "manifest_version = 3\nid = \"acme.go\"\nname = \"Go\"\nversion = \"1.0.0\"\nengine = \"^0.1\"\nactivation = [\"onStartup\"]\n";
    assert!(!problems("sorite-extension", Format::Toml, v3).is_empty());
    // Declared adapters (PF-014): a tool name, never a path or a command.
    let adapter = "manifest_version = 4\nid = \"acme.go\"\nname = \"Go\"\nversion = \"1.0.0\"\npermissions = [{ name = \"process.languageServer\", reason = \"x\" }]\n[host]\napi = \"^0.1\"\n[[contributes.languages]]\nid = \"go\"\nname = \"Go\"\nextensions = [\"go\"]\n[[contributes.adapters]]\nid = \"gopls\"\nkind = \"language-server\"\nlanguages = [\"go\"]\ntool = \"gopls\"\nargs = [\"serve\"]\n";
    assert_eq!(
        problems("sorite-extension", Format::Toml, adapter),
        Vec::<String>::new()
    );
    let path = adapter.replace("tool = \"gopls\"", "tool = \"/usr/bin/gopls\"");
    assert!(!problems("sorite-extension", Format::Toml, &path).is_empty());
    let command = adapter.replace("args = [", "command = \"sh -c gopls\"\nargs = [");
    assert!(!problems("sorite-extension", Format::Toml, &command).is_empty());
    // Format 5 metadata: accepted in format 5 only, links https only.
    let v5 = v4.replace("manifest_version = 4", "manifest_version = 5").replace(
        "permissions = [",
        "tags = [\"go\"]\nlicense = \"MIT\"\nhomepage = \"https://go.example\"\npermissions = [",
    );
    let v5 = v5.replace("\"shell\"", "\"vcs.read\"");
    assert_eq!(
        problems("sorite-extension", Format::Toml, &v5),
        Vec::<String>::new()
    );
    let in_v4 = v5.replace("manifest_version = 5", "manifest_version = 4");
    assert!(!problems("sorite-extension", Format::Toml, &in_v4).is_empty());
    let javascript = v5.replace("https://go.example", "javascript:alert(1)");
    assert!(!problems("sorite-extension", Format::Toml, &javascript).is_empty());
    let upper = v5.replace("[\"go\"]", "[\"Go\"]");
    assert!(!problems("sorite-extension", Format::Toml, &upper).is_empty());
}

#[test]
fn github_actions_completion_offers_job_keys_and_values() {
    let set = set("github-workflow");
    let top: Vec<String> = property_completions(&set, &[], &["on"])
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(
        top.contains(&"jobs".to_owned()) && top.contains(&"name".to_owned()),
        "{top:?}"
    );
    let job = [Segment::Key("jobs".into()), Segment::Key("build".into())];
    let keys: Vec<String> = property_completions(&set, &job, &[])
        .into_iter()
        .map(|c| c.label)
        .collect();
    for want in ["runs-on", "steps", "needs", "env", "timeout-minutes"] {
        assert!(keys.contains(&want.to_owned()), "{want}: {keys:?}");
    }
    let step = [
        Segment::Key("jobs".into()),
        Segment::Key("build".into()),
        Segment::Key("steps".into()),
        Segment::Index(0),
    ];
    let keys: Vec<String> = property_completions(&set, &step, &[])
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(
        keys.contains(&"uses".to_owned()) && keys.contains(&"with".to_owned()),
        "{keys:?}"
    );
    let shell = [
        Segment::Key("defaults".into()),
        Segment::Key("run".into()),
        Segment::Key("shell".into()),
    ];
    let values: Vec<String> = value_completions(&set, &shell)
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(values.contains(&"\"bash\"".to_owned()), "{values:?}");
}
