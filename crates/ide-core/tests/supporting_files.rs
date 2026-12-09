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

fn settle_poll(ide: &mut Ide, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done(ide) {
        assert!(std::time::Instant::now() < deadline, "timed out");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = ide.poll(std::time::Instant::now());
        ide.wait_for_syntax(std::time::Duration::from_secs(5));
    }
}

fn codes(ide: &Ide, id: ide_core::documents::DocumentId) -> Vec<String> {
    problems(ide, id)
        .into_iter()
        .filter_map(|(_, c)| c)
        .collect()
}

/// A local HTTP server answering one schema (the authorised fixture).
fn serve_once(body: &'static str) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/schema.json",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).unwrap();
    });
    (url, handle)
}

#[test]
fn schemas_validate_complete_describe_and_download_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join(".github/workflows")).unwrap();
    fs::create_dir_all(root.join("schemas")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2019\"\n",
    )
    .unwrap();
    fs::write(
        root.join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  build:\n    \n",
    )
    .unwrap();
    fs::write(
        root.join("schemas/local.json"),
        r#"{"properties": {"port": {"type": "integer", "description": "The port"}}}"#,
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        "{\"$schema\": \"./schemas/local.json\", \"port\": \"80\"}",
    )
    .unwrap();
    fs::write(dir.path().join("outside.json"), "{}").unwrap();
    fs::write(root.join("bad.json"), "{\"$schema\": \"../outside.json\"}").unwrap();
    let (url, server) =
        serve_once(r#"{"required": ["name"], "properties": {"name": {"type": "string"}}}"#);
    fs::write(
        root.join("remote.json"),
        format!("{{\"$schema\": \"{url}\"}}"),
    )
    .unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();

    // Bundled schema, offline.
    let cargo = ide.open_file(&root.join("Cargo.toml")).unwrap();
    settle(&mut ide);
    assert_eq!(
        codes(&ide, cargo),
        ["schema"],
        "{:?}",
        problems(&ide, cargo)
    );
    let status = ide.schema_status(cargo).unwrap();
    assert_eq!(
        (status.name.as_str(), status.provenance.as_str()),
        ("Cargo manifest", "built in for `Cargo.toml`")
    );

    // A local schema referenced by the file, inside the workspace only.
    let app = ide.open_file(&root.join("app.json")).unwrap();
    let bad = ide.open_file(&root.join("bad.json")).unwrap();
    settle(&mut ide);
    assert_eq!(
        problems(&ide, app),
        [(
            "Expected an integer, found a string".to_owned(),
            Some("schema".to_owned())
        )]
    );
    assert_eq!(codes(&ide, bad), ["schema-unavailable"]);
    assert!(problems(&ide, bad)[0].0.contains("outside the workspace"));
    let port = ide
        .document(app)
        .unwrap()
        .text
        .text()
        .find("\"port\"")
        .unwrap()
        + 2;
    ide.request_hover(app, port).unwrap();
    let hover = ide.hover().unwrap().text.clone();
    assert!(
        hover.contains("The port")
            && hover.contains("Type: `integer`")
            && hover.contains("referenced by the file"),
        "{hover}"
    );

    // A remote schema: nothing is fetched until the user confirms.
    let remote = ide.open_file(&root.join("remote.json")).unwrap();
    settle(&mut ide);
    assert_eq!(codes(&ide, remote), ["schema-unavailable"]);
    assert!(problems(&ide, remote)[0].0.contains("not downloaded"));
    assert!(ide.download_schema(remote, false).is_err());
    assert_eq!(ide.download_schema(remote, true).unwrap(), url);
    settle_poll(&mut ide, |ide| codes(ide, remote) == ["schema"]);
    server.join().unwrap();
    assert_eq!(
        problems(&ide, remote)[0].0,
        "Missing required property: `name`"
    );

    // Completion from the bundled GitHub Actions schema, inserted as YAML.
    let ci = ide
        .open_file(&root.join(".github/workflows/ci.yml"))
        .unwrap();
    settle(&mut ide);
    let caret = ide
        .document(ci)
        .unwrap()
        .text
        .text()
        .find("build:\n    ")
        .unwrap()
        + "build:\n    ".len();
    ide.set_selection(
        ci,
        ide_core::text::Selection {
            anchor: caret,
            head: caret,
        },
    );
    ide.edit(ci, ide_core::text::EditCommand::Type("ru".into()));
    ide.request_completion(
        ci,
        ide_core::languages::lsp::semantic::CompletionTrigger::Invoked,
    )
    .unwrap();
    let view = ide.completion().expect("open");
    assert_eq!(
        view.entries[0].label,
        "runs-on",
        "{:?}",
        view.entries.iter().map(|e| &e.label).collect::<Vec<_>>()
    );
    ide.completion_accept().unwrap();
    assert!(
        ide.document(ci)
            .unwrap()
            .text
            .text()
            .contains("    runs-on: \n"),
        "{}",
        ide.document(ci).unwrap().text.text()
    );
}

#[test]
fn sorite_settings_and_default_settings_agree_with_their_schema() {
    use ide_core::languages::structured::schema::{SchemaLimits, SchemaSet, validate};
    use ide_core::languages::structured::{Format, Limits, analyze};
    let b = ide_core::schemas::bundled::find("sorite-settings").unwrap();
    let set = SchemaSet::single(b.base_url(), (*b.value()).clone());
    let mut settings = ide_core::config::Settings::default();
    settings
        .files
        .associations
        .insert("*.conf".into(), "toml".into());
    settings
        .schemas
        .associations
        .insert("deploy/*.yaml".into(), "https://example.test/s.json".into());
    let text = toml::to_string(&settings).unwrap();
    let a = analyze(Format::Toml, &text, Limits::default());
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    let problems = validate(&a, &set, SchemaLimits::default());
    assert!(problems.is_empty(), "{problems:?}\n{text}");
    // Every top-level settings key is described by the schema.
    let keys = b.value()["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    for table in text.lines().filter_map(|l| l.strip_prefix('[')).map(|l| {
        l.trim_end_matches(']')
            .split('.')
            .next()
            .unwrap()
            .to_owned()
    }) {
        assert!(keys.contains(&table), "{table} missing from the schema");
    }
    let broken = "font_size = \"big\"\n[editor]\ntab_sise = 2\n";
    let a = analyze(Format::Toml, broken, Limits::default());
    let problems = validate(&a, &set, SchemaLimits::default());
    assert_eq!(problems.len(), 2, "{problems:?}");
}

fn complete_at_end_of(
    ide: &mut Ide,
    id: ide_core::documents::DocumentId,
    after: &str,
) -> Vec<String> {
    let caret = ide.document(id).unwrap().text.text().find(after).unwrap() + after.len();
    ide.set_selection(
        id,
        ide_core::text::Selection {
            anchor: caret,
            head: caret,
        },
    );
    ide.request_completion(
        id,
        ide_core::languages::lsp::semantic::CompletionTrigger::Invoked,
    )
    .unwrap();
    ide.completion()
        .map(|v| v.entries.iter().map(|e| e.label.clone()).collect())
        .unwrap_or_default()
}

#[test]
fn markdown_links_outline_front_matter_and_preview_without_a_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("schemas")).unwrap();
    fs::write(
        root.join("docs/guide.md"),
        "# Guide\n\nIntro.\n\n## Usage\n\nRun it.\n",
    )
    .unwrap();
    fs::write(
        root.join("schemas/page.json"),
        r#"{"required": ["title"], "properties": {"title": {"type": "string"}, "draft": {"type": "boolean"}}}"#,
    )
    .unwrap();
    let readme = "---\n# yaml-language-server: $schema=./schemas/page.json\ndraft: true\n---\n\
                  # Project\n\nSee [guide](docs/guide.md#usage), [gone](docs/gone.md), \
                  [bad](docs/guide.md#nope) and [top](#project).\n\n## Next\n\n\
                  [a](do) [b](docs/guide.md#) [c](#)\n\n<script>alert(1)</script>\n";
    fs::write(root.join("README.md"), readme).unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let id = ide.open_file(&root.join("README.md")).unwrap();
    settle(&mut ide);

    // Lint (with the files on disk) and the front matter's schema.
    let mut got = codes(&ide, id);
    got.sort();
    assert_eq!(
        got,
        [
            "markdown-broken-link",
            "markdown-broken-link",
            "markdown-missing-anchor",
            "schema"
        ],
        "{:?}",
        problems(&ide, id)
    );
    assert!(
        problems(&ide, id)
            .iter()
            .any(|(m, _)| m == "Missing required property: `title`"),
        "{:?}",
        problems(&ide, id)
    );

    // Outline: front matter, then headings by level.
    ide.request_outline(id).unwrap();
    let names: Vec<_> = ide
        .outline(id)
        .unwrap()
        .entries
        .iter()
        .map(|e| (e.depth, e.name.clone()))
        .collect();
    assert_eq!(
        names,
        [
            (0, "Front matter".to_owned()),
            (0, "Project".to_owned()),
            (1, "Next".to_owned())
        ]
    );

    // Completion: paths, this file's anchors, another file's anchors and
    // front matter keys from the schema.
    assert_eq!(complete_at_end_of(&mut ide, id, "[a](do"), ["docs"]);
    ide.completion_accept().unwrap();
    assert!(ide.document(id).unwrap().text.text().contains("[a](docs/)"));
    assert_eq!(
        complete_at_end_of(&mut ide, id, "[b](docs/guide.md#"),
        ["guide", "usage"]
    );
    assert_eq!(
        complete_at_end_of(&mut ide, id, "[c](#"),
        ["next", "project"]
    );
    let keys = complete_at_end_of(&mut ide, id, "draft: true\n");
    assert!(keys.contains(&"title".to_owned()), "{keys:?}");
    ide.completion_close();

    // Following a link opens the file at the heading.
    let text = ide.document(id).unwrap().text.text();
    let link = text.find("docs/guide.md#usage").unwrap();
    ide.set_selection(
        id,
        ide_core::text::Selection {
            anchor: link,
            head: link,
        },
    );
    ide.goto_definition(id).unwrap();
    let mut guide = None;
    settle_poll(&mut ide, |ide| {
        guide = ide
            .documents()
            .find(|d| d.path.ends_with("docs/guide.md"))
            .map(|d| d.id);
        guide.is_some()
    });
    let guide = ide.document(guide.unwrap()).unwrap();
    assert_eq!(guide.text.char_to_line(guide.selection.head), 4);
    assert!(ide.follow_markdown_link(id, "https://example.com").is_err());
    assert!(ide.follow_markdown_link(id, "../../etc/passwd").is_err());

    // The preview is inert HTML with source offsets.
    let (revision, preview) = ide.markdown_preview(id).unwrap();
    assert_eq!(revision, ide.document(id).unwrap().revision().0);
    assert!(preview.html.contains("id=\"project\""));
    assert!(!preview.html.contains("<script"));
    assert!(!preview.html.contains("yaml-language-server"));
}

#[test]
fn lockfiles_and_line_formats_without_a_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("yarn.lock"),
        "# yarn lockfile v1\n\nlodash@^4:\n  version \"4.17.21\"\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "# build\n/target/\n!keep\n").unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\n",
    )
    .unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let cargo = ide.open_file(&root.join("Cargo.lock")).unwrap();
    let yarn = ide.open_file(&root.join("yarn.lock")).unwrap();
    let ignore = ide.open_file(&root.join(".gitignore")).unwrap();
    let editorconfig = ide.open_file(&root.join(".editorconfig")).unwrap();
    settle(&mut ide);

    // Lockfiles: generated status, packages, outline, the navigation hook.
    let generated = ide.language_status(cargo).generated.unwrap();
    assert_eq!(
        (generated.tool, generated.regenerate),
        ("Cargo", "cargo update")
    );
    let lock = ide.locked_packages(cargo).unwrap();
    assert_eq!(lock.format_version.as_deref(), Some("4"));
    let names: Vec<&str> = lock.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["a", "serde"]);
    let at = ide
        .document(cargo)
        .unwrap()
        .text
        .text()
        .find("serde")
        .unwrap();
    assert_eq!(
        ide.locked_package_at(cargo, at).unwrap().version.as_deref(),
        Some("1.0.0")
    );
    ide.request_outline(yarn).unwrap();
    let outline: Vec<_> = ide
        .outline(yarn)
        .unwrap()
        .entries
        .iter()
        .map(|e| (e.name.clone(), e.detail.clone()))
        .collect();
    assert_eq!(outline, [("lodash".to_owned(), Some("4.17.21".to_owned()))]);
    assert!(ide.language_status(ignore).generated.is_none());

    // The first edit of a lockfile warns once; nothing regenerates it.
    let _ = ide.poll(std::time::Instant::now());
    replace(&mut ide, cargo, 0..0, "# x\n");
    replace(&mut ide, cargo, 0..0, "# y\n");
    let warnings: Vec<String> = ide
        .poll(std::time::Instant::now())
        .into_iter()
        .filter_map(|e| match e {
            ide_core::IdeEvent::Notice(ide_core::Notice::Warning(w)) => Some(w),
            _ => None,
        })
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("generated by Cargo") && warnings[0].contains("cargo update"));

    // Line formats: highlighted line by line, outline from sections.
    let spans = ide.syntax_spans(ignore, 0..3);
    let text = ide.document(ignore).unwrap().text.text();
    let classes: Vec<(String, ide_core::languages::syntax::HighlightClass)> = spans
        .into_iter()
        .map(|(r, c)| (text.chars().skip(r.start).take(r.len()).collect(), c))
        .collect();
    assert!(classes.contains(&(
        "# build".into(),
        ide_core::languages::syntax::HighlightClass::Comment
    )));
    assert!(classes.contains(&(
        "!".into(),
        ide_core::languages::syntax::HighlightClass::Operator
    )));
    assert!(problems(&ide, ignore).is_empty());
    ide.request_outline(editorconfig).unwrap();
    let names: Vec<_> = ide
        .outline(editorconfig)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["root", "*", "indent_style"]);
}
