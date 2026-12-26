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
    // Every bundled manifest (format 5) and every older-format manifest
    // the extension crate keeps as a corpus.
    // Bundled extensions sit in category folders (ADR 0078), so walk
    // the whole tree for manifests.
    let mut manifests = Vec::new();
    let mut folders = vec![repo().join("extensions")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path
                .file_name()
                .is_some_and(|name| name == "extension.toml")
            {
                manifests.push(path);
            }
        }
    }
    let bundled = manifests.len();
    assert!(bundled >= 11, "only {bundled} bundled manifests found");
    for corpus in ["corpus", "corpus4"] {
        let dir = repo().join("crates/ide-extensions/tests").join(corpus);
        for entry in std::fs::read_dir(dir).unwrap() {
            manifests.push(entry.unwrap().path());
        }
    }
    manifests.push(repo().join("fixtures/docs-workspaces/icon-pack/extension.toml"));
    assert!(manifests.len() >= 27);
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
fn icon_packs_validate_from_format_6_on() {
    let header = |v: u32| {
        format!(
            "manifest_version = {v}\nid = \"acme.icons\"\nname = \"Icons\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n"
        )
    };
    let pack = "[[contributes.icon_packs]]\nid = \"files\"\nlabel = \"Files\"\nslots = [\"file-icons\"]\nmapping = \"icons/files.toml\"\n";
    let v6 = format!("{}{pack}", header(6));
    assert_eq!(
        problems("sorite-extension", Format::Toml, &v6),
        Vec::<String>::new()
    );
    let v5 = format!("{}{pack}", header(5));
    assert!(!problems("sorite-extension", Format::Toml, &v5).is_empty());
    for (from, to) in [
        ("[\"file-icons\"]", "[]"),
        ("[\"file-icons\"]", "[\"file-icons\", \"file-icons\"]"),
        ("[\"file-icons\"]", "[\"safety-icons\"]"),
        ("files.toml", "files.json"),
        ("label = \"Files\"\n", ""),
    ] {
        let bad = v6.replace(from, to);
        assert!(
            !problems("sorite-extension", Format::Toml, &bad).is_empty(),
            "{to}"
        );
    }
}

#[test]
fn format_5_settings_validate_in_format_5_only() {
    // EM-004A: groups, order, visible_when, scopes, step and slider,
    // reorderable lists, colours and colour sequences.
    let settings = r##"
[[contributes.setting_groups]]
id = "guides"
title = "Guides"
order = 1

[[contributes.settings]]
id = "style"
title = "Style"
group = "guides"
order = 1
scopes = ["workspace", "language"]
value = { enum = { default = "line", values = ["line", "band"] } }

[[contributes.settings]]
id = "opacity"
title = "Opacity"
group = "guides"
visible_when = { setting = "style", equals = "band" }
value = { integer = { default = 40, min = 10, max = 100, step = 10, slider = true } }

[[contributes.settings]]
id = "palette"
title = "Palette"
value = { colour_sequence = { default = ["#ff0000", "#00ff00"] } }

[[contributes.settings]]
id = "words"
title = "Words"
value = { list = { max_items = 4, max_length = 8, reorderable = true } }
"##;
    let header = |v: u32| {
        format!(
            "manifest_version = {v}\nid = \"acme.guides\"\nname = \"Guides\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n"
        )
    };
    let v5 = format!("{}{settings}", header(5));
    assert_eq!(
        problems("sorite-extension", Format::Toml, &v5),
        Vec::<String>::new()
    );
    let v4 = format!("{}{settings}", header(4));
    assert!(!problems("sorite-extension", Format::Toml, &v4).is_empty());
    // One colour too few, a bad colour, and a safety role.
    for bad in [
        "value = { colour_sequence = { default = [\"#ff0000\"] } }",
        "value = { colour_sequence = { default = [\"red\", \"#00ff00\"] } }",
        "value = { colour = { role = \"safety.trust\" } }",
    ] {
        let text = v5.replace(
            "value = { colour_sequence = { default = [\"#ff0000\", \"#00ff00\"] } }",
            bad,
        );
        assert!(
            !problems("sorite-extension", Format::Toml, &text).is_empty(),
            "{bad}"
        );
    }
    // Format 4 settings stay valid in format 4.
    let plain = format!(
        "{}[[contributes.settings]]\nid = \"n\"\ntitle = \"N\"\nscope = \"workspace\"\nvalue = {{ integer = {{ default = 1, min = 0, max = 3 }} }}\n",
        header(4)
    );
    assert_eq!(
        problems("sorite-extension", Format::Toml, &plain),
        Vec::<String>::new()
    );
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

#[test]
fn colour_themes_validate_from_format_6_on() {
    let header = |v: u32| {
        format!(
            "manifest_version = {v}\nid = \"acme.colours\"\nname = \"Colours\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n"
        )
    };
    // Every role the host lets a theme set, and no other.
    let roles: String = ide_contracts::colour_roles::WORKBENCH_ROLES
        .iter()
        .map(|r| format!("{r} = \"#102030\"\n"))
        .collect();
    let theme = format!(
        "[[contributes.color_themes]]\nid = \"night\"\nlabel = \"Night\"\nkind = \"high-contrast-light\"\n[contributes.color_themes.workbench]\n{roles}"
    );
    let v6 = format!("{}{theme}", header(6));
    assert_eq!(
        problems("sorite-extension", Format::Toml, &v6),
        Vec::<String>::new()
    );
    for bad in [
        format!("{}{theme}", header(5)),
        v6.replace("panel = ", "safety_panel = "),
        v6.replace("high-contrast-light", "sepia"),
        v6.replacen("#102030", "blue", 1),
    ] {
        assert!(!problems("sorite-extension", Format::Toml, &bad).is_empty());
    }
}

/// The schema and the host agree on a font profile and a bundle.
#[test]
fn font_profiles_and_bundles_validate_from_format_6_on() {
    let v6 = "manifest_version = 6\nid = \"acme.fonts\"\nname = \"Fonts\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n[[contributes.typography]]\nid = \"deck\"\nlabel = \"Deck\"\ninterface = { family = \"Inter\", size = 12 }\neditor = { family = \"JetBrains Mono\", size = 13, line_height = 1.4, ligatures = true }\n[[contributes.appearance_bundles]]\nid = \"all\"\nlabel = \"All\"\nfile-icons = \"acme.icons/files\"\ntypography = \"deck\"\n";
    assert_eq!(
        problems("sorite-extension", Format::Toml, v6),
        Vec::<String>::new()
    );
    for (from, to) in [
        ("manifest_version = 6", "manifest_version = 5"),
        ("\"Inter\"", "\"Inter, Arial\""),
        ("size = 12", "size = 40"),
        ("line_height = 1.4", "line_height = 9"),
        ("file-icons", "file_icons"),
        (
            "file-icons = \"acme.icons/files\"\ntypography = \"deck\"\n",
            "",
        ),
    ] {
        let bad = v6.replacen(from, to, 1);
        assert!(
            !problems("sorite-extension", Format::Toml, &bad).is_empty(),
            "{to}"
        );
    }
}

/// The schema and the host agree on a service: Docker's own manifest, and
/// one that uses every part it leaves out.
#[test]
fn services_validate_from_format_6_on() {
    let docker =
        std::fs::read_to_string(repo().join("extensions/services/docker/extension.toml")).unwrap();
    let full =
        include_str!("../../ide-extensions/tests/fixtures/service.toml").replace("\r\n", "\n");
    for text in [&docker, &full] {
        assert_eq!(
            problems("sorite-extension", Format::Toml, text),
            Vec::<String>::new()
        );
    }
    for (from, to) in [
        ("manifest_version = 6", "manifest_version = 5"),
        ("\"operate\"", "\"manage\""),
        ("unit = \"percent\"", "unit = \"speed\""),
        ("max_nodes = 5", "max_nodes = 500"),
        ("kinds = [\"job\"]", "kinds = []"),
        ("icon = \"list\"", "icon = \"whale\""),
        ("tool = \"farm\"\n", ""),
        ("filters_text", "filter_text"),
    ] {
        let bad = full.replacen(from, to, 1);
        assert_ne!(bad, full, "{from}");
        assert!(
            !problems("sorite-extension", Format::Toml, &bad).is_empty(),
            "{to}"
        );
    }
}

/// The schema and the host agree on views, tabs and status items.
#[test]
fn surfaces_validate_from_format_6_on() {
    let v6 = "manifest_version = 6\nid = \"acme.desk\"\nname = \"Desk\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n[[contributes.commands]]\nid = \"open-steps\"\ntitle = \"Steps\"\naction = { open_view = \"steps\" }\nmenu_group = \"Desk\"\nmenus = [\"editorContext\"]\n[[contributes.views]]\nid = \"steps\"\ntitle = \"Steps\"\nicon = \"list\"\ndock = \"bottom\"\n[contributes.views.content]\ntree = [{ id = \"a\", label = \"A\" }, { id = \"b\", label = \"B\", parent = \"a\", cells = [\"x\"], commands = [\"open-steps\"] }]\n[[contributes.tabs]]\nid = \"tools\"\ntitle = \"Tools\"\ncontent = { query = \"sorite.toolchain_snapshot\" }\n[[contributes.status_items]]\nid = \"count\"\ntext = \"Problems\"\nquery = \"sorite.problem_counts\"\nrefresh_on = [\"diagnostics\"]\n";
    assert_eq!(
        problems("sorite-extension", Format::Toml, v6),
        Vec::<String>::new()
    );
    for (from, to) in [
        ("manifest_version = 6", "manifest_version = 5"),
        ("\"bottom\"", "\"top\""),
        ("icon = \"list\"", "icon = \"skull\""),
        ("tree = ", "webview = "),
        ("\"sorite.problem_counts\"", "\"rm -rf\""),
        ("\"diagnostics\"", "\"always\""),
        (
            "text = \"Problems\"\nquery = \"sorite.problem_counts\"\n",
            "",
        ),
    ] {
        let bad = v6.replacen(from, to, 1);
        assert!(
            !problems("sorite-extension", Format::Toml, &bad).is_empty(),
            "{to}"
        );
    }
}

/// The schema and the host agree on schemas and run templates.
#[test]
fn project_data_validates_from_format_6_on() {
    let v6 = "manifest_version = 6\nid = \"acme.desk\"\nname = \"Desk\"\nversion = \"1.0.0\"\n[host]\napi = \"^0.1\"\n[[contributes.schemas]]\nid = \"release\"\nlabel = \"Release\"\nfiles = [\"release.yaml\"]\nschema = { file = \"schemas/release.json\" }\n[[contributes.run_templates]]\nid = \"serve\"\ntitle = \"Serve\"\ntype = \"custom\"\nprogram = \"npm\"\nenv = [{ name = \"KEY\", secret = \"desk-key\" }]\n";
    assert_eq!(
        problems("sorite-extension", Format::Toml, v6),
        Vec::<String>::new()
    );
    for (from, to) in [
        ("manifest_version = 6", "manifest_version = 5"),
        ("[\"release.yaml\"]", "[]"),
        ("{ file =", "{ url ="),
        ("release.json", "release.toml"),
        ("\"custom\"", "\"compound\""),
        ("program = \"npm\"\n", ""),
        (", secret = \"desk-key\"", ""),
    ] {
        let bad = v6.replacen(from, to, 1);
        assert!(
            !problems("sorite-extension", Format::Toml, &bad).is_empty(),
            "{to}"
        );
    }
}

/// P4-038: the example of the specification's properties passes, and the
/// mistakes people make are named where they are.
#[test]
fn development_containers_are_checked() {
    let good = r#"{
  "name": "Shop",
  "build": { "dockerfile": "Dockerfile", "context": "..", "args": { "V": "1" } },
  "features": { "ghcr.io/devcontainers/features/node:1": { "version": "22" } },
  "forwardPorts": [3000, "db:5432"],
  "portsAttributes": { "3000": { "label": "web", "onAutoForward": "openPreview" } },
  "remoteEnv": { "PATH": "${containerEnv:PATH}:/extra", "OLD": null },
  "mounts": ["source=v,target=/v,type=volume", { "type": "bind", "source": "/a", "target": "/b" }],
  "postCreateCommand": { "server": "npm start", "db": ["mysql", "-u", "root"] },
  "hostRequirements": { "cpus": 2, "memory": "4gb", "gpu": "optional" },
  "customizations": { "any.tool": { "settings": {} } },
  "aNewProperty": true
}"#;
    assert_eq!(
        problems("devcontainer", Format::Jsonc, good),
        Vec::<String>::new()
    );
    let compose = r#"{ "dockerComposeFile": ["../compose.yaml"], "service": "app" }"#;
    assert_eq!(
        problems("devcontainer", Format::Jsonc, compose),
        Vec::<String>::new()
    );
    for (bad, at) in [
        (r#"{ "name": "x" }"#, "image"),
        (r#"{ "dockerComposeFile": "compose.yaml" }"#, "service"),
        (r#"{ "image": "a", "forwardPorts": [70000] }"#, "70000"),
        (r#"{ "image": "a", "waitFor": "never" }"#, "never"),
        (
            r#"{ "image": "a", "hostRequirements": { "memory": "4 GB" } }"#,
            "4 GB",
        ),
        (
            r#"{ "image": "a", "workspaceMount": "x" }"#,
            "workspaceMount",
        ),
    ] {
        let found = problems("devcontainer", Format::Jsonc, bad);
        assert!(found.iter().any(|p| p.contains(at)), "{bad}: {found:?}");
    }
}
