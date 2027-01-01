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

fn hover_at(ide: &mut Ide, id: ide_core::documents::DocumentId, needle: &str) -> String {
    let at = ide.document(id).unwrap().text.text().find(needle).unwrap();
    ide.request_hover(id, at).unwrap();
    ide.hover().map(|h| h.text.clone()).unwrap_or_default()
}

#[test]
fn git_files_explain_document_and_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("target/debug/app"), "").unwrap();
    fs::write(root.join("src/main.rs"), "").unwrap();
    fs::write(root.join("a.log"), "").unwrap();
    fs::write(root.join("src/b.log"), "").unwrap();
    fs::write(root.join(".gitignore"), "/target/\n*.log\n!src/b.log\nsr\n").unwrap();
    fs::write(root.join(".gitattributes"), "*.sh text eol=lf\n").unwrap();
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"lib\"]\n\tpath = vendor/lib\n\turl = https://example.com/lib.git\n",
    )
    .unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_\n",
    )
    .unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let ignore = ide.open_file(&root.join(".gitignore")).unwrap();
    let attributes = ide.open_file(&root.join(".gitattributes")).unwrap();
    let modules = ide.open_file(&root.join(".gitmodules")).unwrap();
    let editorconfig = ide.open_file(&root.join(".editorconfig")).unwrap();
    settle(&mut ide);

    // The ignore matcher explains each pattern.
    let target = ide.pattern_matches(ignore, 0).unwrap();
    assert_eq!(target.paths, [std::path::PathBuf::from("target")]);
    let logs = ide.pattern_matches(ignore, 1).unwrap();
    assert_eq!(
        logs.paths,
        [
            std::path::PathBuf::from("a.log"),
            std::path::PathBuf::from("src/b.log")
        ]
    );
    let negated = ide.pattern_matches(ignore, 2).unwrap();
    assert!(negated.negated);
    assert_eq!(negated.paths, [std::path::PathBuf::from("src/b.log")]);
    let hover = hover_at(&mut ide, ignore, "*.log");
    assert!(
        hover.contains("Matches 2 paths") && hover.contains("`a.log`"),
        "{hover}"
    );
    // Go to Definition lists the files.
    let caret = ide
        .document(ignore)
        .unwrap()
        .text
        .text()
        .find("*.log")
        .unwrap();
    ide.set_selection(
        ignore,
        ide_core::text::Selection {
            anchor: caret,
            head: caret,
        },
    );
    ide.goto_definition(ignore).unwrap();
    assert_eq!(ide.locations().unwrap().items.len(), 2);
    // Path completion next to the file.
    assert_eq!(complete_at_end_of(&mut ide, ignore, "\nsr"), ["src"]);
    ide.completion_close();

    // Attribute and property documentation, completion of keys.
    assert!(hover_at(&mut ide, attributes, "eol=lf").contains("Line ending in the working tree"));
    let path_hover = hover_at(&mut ide, modules, "path =");
    assert!(path_hover.contains("does not exist yet"), "{path_hover}");
    assert!(hover_at(&mut ide, editorconfig, "indent_style").contains("tabs or spaces"));
    let keys = complete_at_end_of(&mut ide, editorconfig, "indent_");
    assert!(keys.contains(&"indent_size".to_owned()), "{keys:?}");
}

#[test]
fn editorconfig_is_applied_to_typing_formatting_and_saving() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 2\ntrim_trailing_whitespace = true\n\
         insert_final_newline = true\nend_of_line = crlf\n[Makefile]\nindent_style = tab\n",
    )
    .unwrap();
    fs::write(root.join("src/a.txt"), "x  \ny").unwrap();
    fs::write(root.join("Makefile"), "all:\n").unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let a = ide.open_file(&root.join("src/a.txt")).unwrap();
    let make = ide.open_file(&root.join("Makefile")).unwrap();
    assert_eq!(ide.indent_unit_of(a), ide_core::text::IndentUnit::Spaces(2));
    assert_eq!(ide.indent_unit_of(make), ide_core::text::IndentUnit::Tab);
    let f = ide.formatting_of(a).unwrap();
    assert_eq!((f.tab_size, f.insert_spaces), (2, true));
    // Typing an indentation uses the unit.
    ide.set_selection(make, ide_core::text::Selection { anchor: 5, head: 5 });
    ide.edit(make, ide_core::text::EditCommand::Indent);
    assert_eq!(ide.document(make).unwrap().text.text(), "all:\n\t");
    // Saving trims, adds the final newline and writes CRLF; undo restores.
    ide.save(a).unwrap();
    assert_eq!(fs::read(root.join("src/a.txt")).unwrap(), b"x\r\ny\r\n");
    assert_eq!(ide.document(a).unwrap().text.text(), "x\ny\n");
    assert!(!ide.document(a).unwrap().is_dirty());
}

/// P4-023: a file's own indentation is used when neither EditorConfig nor
/// a language setting says (a two-space TypeScript file no longer shows
/// "Spaces: 4"); the setting turns detection off, and a reload detects
/// again.
#[test]
fn indentation_is_detected_from_the_file_below_editorconfig_and_settings() {
    use ide_core::text::IndentUnit;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("conf")).unwrap();
    let two = "function a() {\n  if (x) {\n    y();\n  }\n}\n";
    fs::write(root.join("two.ts"), two).unwrap();
    fs::write(
        root.join("tabs.ts"),
        "function a() {\n\tif (x) {\n\t\ty();\n\t}\n}\n",
    )
    .unwrap();
    fs::write(root.join("conf/two.ts"), two).unwrap();
    fs::write(root.join("conf/.editorconfig"), "[*]\nindent_size = 8\n").unwrap();
    fs::write(root.join("flat.ts"), "a();\nb();\n").unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let open = |ide: &mut ide_core::Ide, rel: &str| ide.open_file(&root.join(rel)).unwrap();
    let a = open(&mut ide, "two.ts");
    assert_eq!(ide.indent_unit_of(a), IndentUnit::Spaces(2));
    let t = open(&mut ide, "tabs.ts");
    assert_eq!(ide.indent_unit_of(t), IndentUnit::Tab);
    let c = open(&mut ide, "conf/two.ts");
    assert_eq!(
        ide.indent_unit_of(c),
        IndentUnit::Spaces(8),
        "EditorConfig wins"
    );
    let flat = open(&mut ide, "flat.ts");
    assert_eq!(
        ide.indent_unit_of(flat),
        IndentUnit::Spaces(4),
        "nothing to detect: the default"
    );
    // A reload detects again.
    fs::write(
        root.join("two.ts"),
        "function a() {\n    if (x) {\n        y();\n    }\n}\n",
    )
    .unwrap();
    ide.reload(a).unwrap();
    assert_eq!(ide.indent_unit_of(a), IndentUnit::Spaces(4));

    // A language setting wins; detection can be turned off.
    let mut ide = new_ide(
        &dir.path().join("config2"),
        "[language.typescript]\ntab_size = 3\n",
    );
    ide.open_workspace(&root).unwrap();
    let t = open(&mut ide, "tabs.ts");
    assert_eq!(ide.indent_unit_of(t), IndentUnit::Spaces(3));
    let mut ide = new_ide(
        &dir.path().join("config3"),
        "[editor]\ndetect_indentation = false\n",
    );
    ide.open_workspace(&root).unwrap();
    let t = open(&mut ide, "tabs.ts");
    assert_eq!(ide.indent_unit_of(t), IndentUnit::Spaces(4));
}

#[test]
fn yaml_anchors_navigate_and_json_formats_in_the_core() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("conf.yml"),
        "base: &defaults\n  a: 1\none: *defaults\ntwo:\n  <<: *defaults\n",
    )
    .unwrap();
    fs::write(root.join("data.json"), "{\"a\":[1,2],\"b\":{}}").unwrap();
    fs::write(root.join("broken.json"), "{\"a\":").unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let yaml = ide.open_file(&root.join("conf.yml")).unwrap();
    let json = ide.open_file(&root.join("data.json")).unwrap();
    let broken = ide.open_file(&root.join("broken.json")).unwrap();
    settle(&mut ide);

    // An alias goes to its anchor; the anchor lists its aliases.
    let text = ide.document(yaml).unwrap().text.text();
    let alias = text.find("*defaults").unwrap() + 1;
    ide.set_selection(
        yaml,
        ide_core::text::Selection {
            anchor: alias,
            head: alias,
        },
    );
    ide.goto_definition(yaml).unwrap();
    let head = ide.document(yaml).unwrap().selection.head;
    assert_eq!(
        ide.document(yaml).unwrap().text.char_to_line(head),
        1,
        "at the anchored mapping"
    );
    let events = ide.poll(std::time::Instant::now());
    assert!(events.contains(&ide_core::IdeEvent::Navigate(yaml)));
    ide.find_references(yaml).unwrap();
    let refs = ide.locations().unwrap();
    assert_eq!(refs.items.len(), 3, "{refs:?}");

    // JSON is formatted in the core with the document's indentation.
    ide.format_document(json).unwrap();
    assert_eq!(
        ide.document(json).unwrap().text.text(),
        "{\n    \"a\": [\n        1,\n        2\n    ],\n    \"b\": {}\n}\n"
    );
    assert!(ide.format_document(broken).is_err());
}

#[test]
fn nested_ignore_patterns_agree_with_git() {
    if std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("git is not installed: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("sub/deep")).unwrap();
    fs::create_dir_all(root.join("other")).unwrap();
    for f in [
        "sub/x.tmp",
        "sub/deep/y.tmp",
        "other/z.tmp",
        "sub/keep.tmp",
        "sub/a.txt",
    ] {
        fs::write(root.join(f), "").unwrap();
    }
    fs::write(root.join("sub/.gitignore"), "*.tmp\n!keep.tmp\n/a.txt\n").unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    git(&["init", "-q"]);
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let ignore = ide.open_file(&root.join("sub/.gitignore")).unwrap();
    settle(&mut ide);
    let rescued = ide.pattern_matches(ignore, 1).unwrap();
    assert!(rescued.negated, "`!keep.tmp` re-includes what it matches");
    let ours: Vec<String> = [0, 2]
        .iter()
        .flat_map(|&line| ide.pattern_matches(ignore, line).unwrap().paths)
        .filter(|p| !rescued.paths.contains(p))
        // Git spells paths with `/` on every platform.
        .map(|p| {
            let parts: Vec<_> = p.iter().map(|c| c.to_string_lossy().into_owned()).collect();
            format!("sub/{}", parts.join("/"))
        })
        .collect();
    let out = git(&["ls-files", "--others", "--ignored", "--exclude-standard"]);
    let mut theirs: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    theirs.sort();
    let mut ours_sorted = ours.clone();
    ours_sorted.sort();
    assert_eq!(
        ours_sorted, theirs,
        "Git ignores exactly what the pattern explanation lists"
    );
}

#[test]
fn schema_values_get_reviewable_quick_fixes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2019\"\n";
    fs::write(root.join("Cargo.toml"), manifest).unwrap();
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let id = ide.open_file(&root.join("Cargo.toml")).unwrap();
    settle_poll(&mut ide, |ide| codes(ide, id).iter().any(|c| c == "schema"));
    let at = manifest.find("2019").unwrap();
    ide.set_selection(
        id,
        ide_core::text::Selection {
            anchor: at,
            head: at,
        },
    );
    ide.request_code_actions(id).unwrap();
    let _ = ide.poll(std::time::Instant::now());
    let titles: Vec<String> = ide
        .code_actions()
        .expect("a menu of fixes")
        .into_iter()
        .map(|a| a.title)
        .collect();
    assert!(
        titles.contains(&"Change to \"2021\"".to_owned()),
        "{titles:?}"
    );
    let index = titles
        .iter()
        .position(|t| t == "Change to \"2021\"")
        .unwrap();
    let events = ide.choose_code_action(index).unwrap();
    let proposal = events
        .into_iter()
        .find_map(|e| match e {
            ide_core::IdeEvent::Review(p) => Some(p),
            _ => None,
        })
        .expect("the fix is proposed for review");
    assert_eq!(
        ide.document(id).unwrap().text.text(),
        manifest,
        "nothing changes before review"
    );
    ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(
        ide.document(id)
            .unwrap()
            .text
            .text()
            .contains("edition = \"2021\"")
    );
    settle_poll(&mut ide, |ide| {
        !codes(ide, id).iter().any(|c| c == "schema")
    });

    // Nothing to fix elsewhere.
    ide.set_selection(id, ide_core::text::Selection { anchor: 0, head: 0 });
    ide.request_code_actions(id).unwrap();
    let _ = ide.poll(std::time::Instant::now());
    assert!(ide.code_actions().is_none());
}

#[test]
fn project_schema_associations_rank_below_the_users_and_follow_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join(".sorite")).unwrap();
    fs::create_dir_all(root.join("conf")).unwrap();
    fs::create_dir_all(root.join("schemas")).unwrap();
    fs::write(
        root.join("schemas/conf.json"),
        r#"{"type": "object", "required": ["name"]}"#,
    )
    .unwrap();
    let project = "[associations]\n\"conf/*.json\" = \"schemas/conf.json\"\n";
    fs::write(root.join(".sorite/schemas.toml"), project).unwrap();
    fs::write(root.join("conf/app.json"), "{}").unwrap();
    fs::write(root.join("conf/other.json"), "{}").unwrap();
    // The user's own association wins over the project's.
    let mut ide = new_ide(
        &dir.path().join("config"),
        "[schemas.associations]\n\"other.json\" = \"cargo\"\n",
    );
    ide.open_workspace(&root).unwrap();
    let app = ide.open_file(&root.join("conf/app.json")).unwrap();
    let other = ide.open_file(&root.join("conf/other.json")).unwrap();
    settle_poll(&mut ide, |ide| {
        codes(ide, app).iter().any(|c| c == "schema")
    });
    let status = ide.schema_status(app).unwrap();
    assert_eq!(
        status.provenance, "the project's association `conf/*.json`",
        "{status:?}"
    );
    assert!(status.problem.is_none(), "{status:?}");
    assert_eq!(
        ide.schema_status(other).unwrap().provenance,
        "your association `other.json`"
    );

    // Editing the project file (unsaved) applies at once.
    let file = ide.open_file(&root.join(".sorite/schemas.toml")).unwrap();
    replace(
        &mut ide,
        file,
        0..project.chars().count(),
        "[associations]\n",
    );
    settle_poll(&mut ide, |ide| {
        ide.schema_status(app).is_none() && !codes(ide, app).iter().any(|c| c == "schema")
    });

    // An invalid file is ignored with a notice, never half-applied.
    replace(
        &mut ide,
        file,
        0.."[associations]\n".chars().count(),
        "[associations]\n\"conf/*.json\" = \"schemas/conf.json\"\nunknown = 1\n",
    );
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = ide.poll(std::time::Instant::now());
    }
    assert!(ide.schema_status(app).is_none(), "nothing half-applied");
    // Fixing it applies the association again.
    let len = ide.document(file).unwrap().text.len_chars();
    replace(
        &mut ide,
        file,
        0..len,
        "[associations]\n\"conf/*.json\" = \"schemas/conf.json\"\n",
    );
    settle_poll(&mut ide, |ide| {
        codes(ide, app).iter().any(|c| c == "schema")
    });
}

/// An OpenAPI document is checked by the schema of the version that it says
/// it has, whatever the file is called.
#[test]
fn openapi_documents_are_checked_by_their_declared_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("v31")).unwrap();
    let body = |version: &str, schema: &str| {
        format!(
            "openapi: {version}\ninfo:\n  title: Shop\n  version: '1.0'\npaths:\n  /orders/{{id}}:\n    get:\n      parameters:\n        - name: id\n          in: path\n          required: true\n          schema:\n            {schema}\n      responses:\n        '200':\n          description: The order\n"
        )
    };
    let files = [
        // `nullable` is a word of 3.0 only, a list of types one of 3.1.
        ("openapi.yaml", body("3.0.3", "nullable: true"), "OpenAPI 3.0", 0),
        ("shop.yaml", body("3.1.1", "type: [integer, 'null']"), "OpenAPI 3.1", 0),
        ("new.yml", body("3.2.0", "type: [integer, 'null']"), "OpenAPI 3.2", 0),
        ("mixed.yaml", body("3.0.3", "type: [integer, 'null']"), "OpenAPI 3.0", 1),
        ("wrong.yaml", body("3.1.0", "type: whole"), "OpenAPI 3.1", 1),
        // Missing `info`, and an operation key OpenAPI does not define.
        (
            "broken.openapi.yaml",
            "openapi: 3.0.0\npaths:\n  /orders:\n    fetch:\n      responses: {}\n".into(),
            "OpenAPI 3.0",
            2,
        ),
        (
            "v31/openapi.json",
            r#"{"openapi": "3.1.0", "info": {"title": "Shop", "version": "1"}, "webhooks": {}, "path": {}}"#.into(),
            "OpenAPI 3.1",
            1,
        ),
        ("v31/new.openapi.yaml", "info: {}\n".into(), "OpenAPI document", 0),
    ];
    for (name, text, _, _) in &files {
        fs::write(root.join(name), text).unwrap();
    }
    let mut ide = new_ide(&dir.path().join("config"), "");
    ide.open_workspace(&root).unwrap();
    let docs = files
        .each_ref()
        .map(|f| ide.open_file(&root.join(f.0)).unwrap());
    settle(&mut ide);
    for (doc, (name, _, schema, least)) in docs.into_iter().zip(&files) {
        let found = problems(&ide, doc);
        assert_eq!(ide.schema_status(doc).unwrap().name, *schema, "{name}");
        assert!(
            found.len() >= *least && (*least > 0 || found.is_empty()),
            "{name}: {found:?}"
        );
        assert!(
            found.iter().all(|(_, c)| c.as_deref() == Some("schema")),
            "{name}: {found:?}"
        );
    }
    let missing = problems(&ide, docs[5]);
    assert!(
        missing.iter().any(|(m, _)| m.contains("info")),
        "{missing:?}"
    );
    let misspelt = problems(&ide, docs[6]);
    assert!(
        misspelt[0].0.contains("did you mean `paths`?"),
        "{misspelt:?}"
    );
}
