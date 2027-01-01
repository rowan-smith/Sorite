//! Phase 3 021: compiled artifact inspection in the core. The built-in
//! archive provider reads real archives; synthetic providers registered
//! through the same path stand for slow, panicking, hostile and mapping
//! inspectors.

use std::fs;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_ai::host::{AiHost, ContextRequest, HostError};
use ide_contracts::{ExtensionId, Origin};
use ide_core::artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, ArtifactTarget, ArtifactView,
    Budget, DocumentEntry, DocumentView, Hit, Inspection, Limits, Mapping, MappingTarget, MetaNode,
    Probe, Provenance, Registration, ToolArg, ToolRequest, VirtualDocument,
};
use ide_core::config::ConfigPaths;
use ide_core::invalidations::Invalidation;
use ide_core::notifications::NotificationLevel;
use ide_core::{Ide, IdeOptions};
use zip::write::SimpleFileOptions;

fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in members {
        w.start_file(*name, options).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const SOURCE: &str =
    "package com.acme;\npublic class App {\n  public static void main(String[] a) {}\n}\n";

fn jar(version: &str) -> Vec<u8> {
    zip(&[
        (
            "META-INF/MANIFEST.MF",
            format!("Manifest-Version: 1.0\nImplementation-Version: {version}\n").as_bytes(),
        ),
        ("com/acme/App.class", b"\xca\xfe\xba\xbe\0\0\0\x41"),
        ("com/acme/App.java", SOURCE.as_bytes()),
        ("com/acme/Hidden.class", b"\xca\xfe\xba\xbe"),
    ])
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settled(ide: &mut Ide, id: ide_core::artifacts::ArtifactId) -> ArtifactView {
    until(ide, "the inspection", |ide| {
        ide.artifact(id).is_some_and(|e| !e.busy())
    });
    ide.artifact(id).unwrap().view.clone()
}

fn ready(ide: &mut Ide, id: ide_core::artifacts::ArtifactId) -> Arc<Inspection> {
    match settled(ide, id) {
        ArtifactView::Ready(inspection) => inspection,
        other => panic!("not inspected: {other:?}"),
    }
}

fn failure(ide: &mut Ide, id: ide_core::artifacts::ArtifactId) -> String {
    match settled(ide, id) {
        ArtifactView::Failed(why) => why,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn document(
    ide: &mut Ide,
    id: ide_core::artifacts::ArtifactId,
    key: &str,
) -> Result<Arc<VirtualDocument>, String> {
    ide.open_artifact_document(id, key)?;
    until(ide, "the document", |ide| {
        !matches!(
            ide.artifact(id).and_then(|e| e.document(key)),
            Some(DocumentView::Loading)
        )
    });
    match ide.artifact(id).and_then(|e| e.document(key)) {
        Some(DocumentView::Ready(d)) => Ok(Arc::clone(d)),
        Some(DocumentView::Failed(why)) => Err(why.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_jar_is_inspected_read_only_with_documents_search_and_navigation() {
    let mut f = fixture();
    let path = f.root.join("lib/app.jar");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, jar("1.0")).unwrap();
    let before = (
        fs::read(&path).unwrap(),
        fs::metadata(&path).unwrap().modified().unwrap(),
    );
    f.ide.take_invalidations();

    let id = f.ide.inspect_artifact(&path).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert!(
        f.ide
            .take_invalidations()
            .contains(&Invalidation::Artifacts)
    );
    assert_eq!(inspection.kind, "Java archive");
    assert!(
        inspection
            .summary
            .iter()
            .any(|(k, v)| k == "Implementation-Version" && v == "1.0"),
        "{:?}",
        inspection.summary
    );
    let entry = f.ide.artifact(id).unwrap();
    // JARs go to the Java inspector, which shows the archive's members
    // too; these class files are only headers, so they stay listed as the
    // archive lists them, with a warning each.
    assert_eq!(entry.provider.as_ref().unwrap().0, "sorite.java/bytecode");
    assert!(
        inspection
            .warnings
            .iter()
            .any(|w| w.starts_with("com/acme/App.class:")),
        "{:?}",
        inspection.warnings
    );
    assert!(!entry.stale);
    // The inspection was reported as an operation and finished.
    let page = f.ide.notifications_since(0);
    let note = page
        .changed
        .iter()
        .find(|n| n.title == "Inspecting app.jar")
        .expect("a notification");
    assert_eq!(note.level, NotificationLevel::Success, "{note:?}");
    assert!(note.progress.is_none());

    // Mapped and unmapped symbols.
    let app = inspection
        .symbols
        .iter()
        .position(|s| s.name == "com.acme.App")
        .unwrap();
    let hidden = inspection
        .symbols
        .iter()
        .position(|s| s.name == "com.acme.Hidden")
        .unwrap();
    let ArtifactTarget::Document { key, line } = f.ide.artifact_symbol_target(id, app).unwrap()
    else {
        panic!("App has its source in the archive");
    };
    assert_eq!((key.as_str(), line), ("com/acme/App.java", 1));
    assert!(matches!(
        f.ide.artifact_symbol_target(id, hidden).unwrap(),
        ArtifactTarget::Unmapped(why) if why.contains("no source for com.acme.Hidden")
    ));

    // The virtual document: the stored text, labelled, never editable.
    let doc = document(&mut f.ide, id, &key).unwrap();
    assert_eq!(doc.text, SOURCE);
    assert_eq!(doc.provenance, Provenance::Original);
    assert!(matches!(
        f.ide.artifact_target(id, &key, 2).unwrap(),
        ArtifactTarget::Unmapped(_)
    ));
    assert!(
        f.ide
            .artifact_document_search(id, &key, "class App")
            .contains(&Hit::Line { line: 2, column: 7 })
    );
    let hits = f.ide.artifact_search(id, "app");
    assert!(hits.contains(&Hit::Symbol { index: app }), "{hits:?}");
    // A key the inspection did not list is refused.
    assert!(
        f.ide
            .open_artifact_document(id, "../../etc/passwd")
            .is_err()
    );

    // Inspecting never changes the file.
    assert_eq!(fs::read(&path).unwrap(), before.0);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before.1);
    assert!(f.ide.close_artifact(id));
    assert!(f.ide.artifacts().is_empty());
}

#[test]
fn the_same_bytes_are_inspected_once() {
    let mut f = fixture();
    let a = f.root.join("a.jar");
    let b = f.root.join("b.jar");
    fs::write(&a, jar("1.0")).unwrap();
    fs::write(&b, jar("1.0")).unwrap();
    let first = f.ide.inspect_artifact(&a).unwrap();
    ready(&mut f.ide, first);
    let calls = f.ide.artifact_provider_calls();
    let second = f.ide.inspect_artifact(&b).unwrap();
    ready(&mut f.ide, second);
    assert_eq!(
        f.ide.artifact_provider_calls(),
        calls,
        "served from the cache"
    );
    // Opening the same path again returns the same artifact, uninspected.
    assert_eq!(f.ide.inspect_artifact(&a).unwrap(), first);
    assert_eq!(f.ide.artifact_provider_calls(), calls);
}

#[test]
fn a_changed_artifact_becomes_stale_and_shows_no_text_from_other_bytes() {
    let mut f = fixture();
    let path = f.root.join("app.jar");
    fs::write(&path, jar("1.0")).unwrap();
    let id = f.ide.inspect_artifact(&path).unwrap();
    ready(&mut f.ide, id);
    f.ide.take_invalidations();

    // Rewrite it with other bytes (and a different size).
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, jar("2.0.0-changed")).unwrap();
    until(&mut f.ide, "the stale mark", |ide| {
        ide.artifact(id).is_some_and(|e| e.stale)
    });
    assert!(
        f.ide
            .take_invalidations()
            .contains(&Invalidation::Artifacts)
    );
    // What is shown is still the earlier inspection, marked stale.
    assert!(f.ide.artifact(id).unwrap().inspection().is_some());
    let err = document(&mut f.ide, id, "com/acme/App.java").unwrap_err();
    assert!(err.contains("changed after it was inspected"), "{err}");

    // Inspecting again reads the new bytes.
    f.ide.refresh_artifact(id).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert!(!f.ide.artifact(id).unwrap().stale);
    assert!(inspection.summary.iter().any(|(_, v)| v == "2.0.0-changed"));
    assert!(document(&mut f.ide, id, "com/acme/App.java").is_ok());
}

#[test]
fn damaged_unknown_oversized_and_outside_files_are_refused() {
    let mut f = fixture();
    // Damaged archive.
    let bad = f.root.join("bad.jar");
    fs::write(&bad, b"PK\x03\x04 this is not a zip").unwrap();
    let id = f.ide.inspect_artifact(&bad).unwrap();
    let why = failure(&mut f.ide, id);
    assert!(!why.is_empty());
    // A file no inspector reads.
    let text = f.root.join("notes.txt");
    fs::write(&text, "hello").unwrap();
    let id = f.ide.inspect_artifact(&text).unwrap();
    assert!(failure(&mut f.ide, id).contains("no installed inspector"));
    // Over the input limit: never read whole.
    f.ide.set_artifact_limits(Limits {
        max_input_bytes: 64,
        ..Limits::default()
    });
    let big = f.root.join("big.jar");
    fs::write(&big, jar("1.0")).unwrap();
    let id = f.ide.inspect_artifact(&big).unwrap();
    assert!(failure(&mut f.ide, id).contains("larger than"));
    f.ide.set_artifact_limits(Limits::default());
    // A zip bomb inside an archive (ratio over the limit).
    let bomb = f.root.join("bomb.jar");
    fs::write(
        &bomb,
        zip(&[("META-INF/MANIFEST.MF", &vec![b'a'; 8 << 20])]),
    )
    .unwrap();
    let id = f.ide.inspect_artifact(&bomb).unwrap();
    // Listed from the directory only: the oversized member is never
    // expanded (no manifest summary) nor offered as a document.
    let inspection = ready(&mut f.ide, id);
    assert_eq!(inspection.kind, "ZIP archive", "{inspection:?}");
    assert!(inspection.documents.is_empty(), "{inspection:?}");
    assert!(
        inspection
            .summary
            .iter()
            .any(|(k, v)| k == "Size" && v.contains("expands to 8.0 MiB")),
        "{inspection:?}"
    );
    // Outside the open folders, or through `..`.
    let outside = f.root.parent().unwrap().join("outside.jar");
    fs::write(&outside, jar("1.0")).unwrap();
    assert!(f.ide.inspect_artifact(&outside).is_err());
    assert!(
        f.ide
            .inspect_artifact(&f.root.join("../outside.jar"))
            .is_err()
    );
    // A link inside the folder is never followed.
    #[cfg(unix)]
    {
        let link = f.root.join("link.jar");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let id = f.ide.inspect_artifact(&link).unwrap();
        assert!(failure(&mut f.ide, id).contains("link"));
    }
}

#[test]
fn two_versions_are_compared() {
    let mut f = fixture();
    let old = f.root.join("old.jar");
    let new = f.root.join("new.jar");
    fs::write(&old, jar("1.0")).unwrap();
    fs::write(
        &new,
        zip(&[
            ("META-INF/MANIFEST.MF", b"Implementation-Version: 2.0\n"),
            ("com/acme/App.class", b"\xca\xfe\xba\xbe\0\0\0\x41\0\0"),
            ("com/acme/Added.class", b"\xca\xfe\xba\xbe"),
        ]),
    )
    .unwrap();
    let a = f.ide.inspect_artifact(&old).unwrap();
    let b = f.ide.inspect_artifact(&new).unwrap();
    ready(&mut f.ide, a);
    ready(&mut f.ide, b);
    let diff = f.ide.compare_artifacts(a, b).unwrap();
    assert!(
        diff.added.iter().any(|p| p.ends_with("Added.class")),
        "{diff:?}"
    );
    assert!(
        diff.removed.iter().any(|p| p.ends_with("Hidden.class")),
        "{diff:?}"
    );
    assert!(
        diff.summary
            .iter()
            .any(|(k, o, n)| k == "Implementation-Version" && o == "1.0" && n == "2.0"),
        "{diff:?}"
    );
}

// ---- synthetic providers ------------------------------------------------------

/// Behaviour chosen by the first bytes of the artifact.
#[derive(Debug, Default)]
struct Synthetic {
    /// Released by the test; the `HANG` inspector ignores its budget until
    /// then.
    release: Arc<AtomicBool>,
}

const DECOMPILED: &str = "class Lib {\n  int f() {\n    return 1;\n  }\n}\n";

impl ArtifactProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic inspector"
    }
    fn sniff(&self, probe: &Probe<'_>) -> bool {
        probe.head.starts_with(b"SYN:")
    }
    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        match &input.bytes[4..] {
            b"panic" => panic!("synthetic inspector bug"),
            b"hang" => {
                // Never looks at the budget until released.
                while !self.release.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(Inspection::default())
            }
            b"slow" => loop {
                budget.check()?;
                std::thread::sleep(Duration::from_millis(5));
            },
            b"tool" => Ok(Inspection {
                kind: "Synthetic library".into(),
                documents: vec![DocumentEntry {
                    key: "Lib.tool".into(),
                    title: "Lib (by a tool)".into(),
                    provenance: Provenance::Decompiled,
                    tool: Some(ToolRequest {
                        tool: "sorite-test-absent-tool".into(),
                        args: vec![ToolArg::Text("-x".into()), ToolArg::Input],
                        language: Some("java".into()),
                        missing: "The absent tool is not installed.".into(),
                    }),
                }],
                ..Inspection::default()
            }),
            b"flood" => Ok(Inspection {
                kind: "flood".into(),
                nodes: (0..budget.limits.max_items * 3 + 1)
                    .map(|i| MetaNode {
                        depth: 0,
                        label: format!("n{i}"),
                        detail: None,
                        document: None,
                        warning: None,
                    })
                    .collect(),
                ..Inspection::default()
            }),
            _ => Ok(Inspection {
                kind: "Synthetic library".into(),
                symbols: vec![ArtifactSymbol {
                    name: "Lib".into(),
                    kind: "class".into(),
                    document: Some("Lib.decompiled".into()),
                    line: Some(1),
                    unmapped: None,
                }],
                documents: vec![
                    DocumentEntry {
                        key: "Lib.decompiled".into(),
                        title: "Lib (decompiled)".into(),
                        provenance: Provenance::Decompiled,
                        tool: None,
                    },
                    DocumentEntry {
                        key: "huge".into(),
                        title: "Too long".into(),
                        provenance: Provenance::Generated,
                        tool: None,
                    },
                ],
                ..Inspection::default()
            }),
        }
    }
    fn document(
        &self,
        _: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        let text = match key {
            "Lib.decompiled" => DECOMPILED.to_owned(),
            // Over the document limit: the host refuses it.
            "huge" => "x".repeat(budget.limits.max_document_bytes + 1),
            other => return Err(ArtifactError::NotFound(other.into())),
        };
        Ok(VirtualDocument {
            key: key.into(),
            title: key.into(),
            language: Some("java".into()),
            text,
            provenance: Provenance::Decompiled,
            mappings: vec![
                Mapping {
                    line: 1,
                    target: MappingTarget::Source {
                        path: "com/acme/Lib.java".into(),
                        line: 3,
                    },
                },
                Mapping {
                    line: 2,
                    target: MappingTarget::Document {
                        key: "Lib.decompiled".into(),
                        line: 4,
                    },
                },
                Mapping {
                    line: 3,
                    target: MappingTarget::Source {
                        path: "com/acme/Missing.java".into(),
                        line: 1,
                    },
                },
            ],
            unmapped: Some("only some lines carry debug information".into()),
            truncated: false,
            addresses: Vec::new(),
        })
    }
}

fn with_synthetic(f: &mut Fixture) -> Arc<AtomicBool> {
    let release = Arc::new(AtomicBool::new(false));
    let registration = Registration {
        provider: Arc::new(Synthetic {
            release: Arc::clone(&release),
        }),
        origin: Origin::Extension {
            id: ExtensionId::parse("acme.tools").unwrap(),
        },
    };
    assert!(f.ide.register_artifact_provider(registration));
    // The same id again is refused.
    assert!(!f.ide.register_artifact_provider(Registration {
        provider: Arc::new(Synthetic::default()),
        origin: Origin::Extension {
            id: ExtensionId::parse("acme.tools").unwrap(),
        },
    }));
    let ids: Vec<String> = f
        .ide
        .artifact_providers()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    // The bundled language modules' readers, the generic archive reader,
    // then registered ones.
    assert_eq!(
        ids,
        [
            "sorite.csharp/assembly",
            "sorite.java/bytecode",
            "sorite.javascript/generated",
            "sorite.sql/plan",
            "sorite.artifacts/archive",
            "sorite.artifacts/native",
            "acme.tools/synthetic"
        ]
    );
    release
}

fn write(f: &Fixture, name: &str, body: &str) -> PathBuf {
    let path = f.root.join(name);
    fs::write(&path, format!("SYN:{body}")).unwrap();
    path
}

#[test]
fn a_panicking_or_flooding_provider_fails_alone() {
    let mut f = fixture();
    with_synthetic(&mut f);
    let id = f
        .ide
        .inspect_artifact(&write(&f, "p.lib", "panic"))
        .unwrap();
    assert!(failure(&mut f.ide, id).contains("panicked"));
    let id = f
        .ide
        .inspect_artifact(&write(&f, "f.lib", "flood"))
        .unwrap();
    assert!(failure(&mut f.ide, id).contains("out of bounds"));
    // The session goes on: a good artifact still inspects.
    let id = f.ide.inspect_artifact(&write(&f, "ok.lib", "ok")).unwrap();
    assert_eq!(ready(&mut f.ide, id).kind, "Synthetic library");
    // An oversized virtual document is refused by the host.
    let err = document(&mut f.ide, id, "huge").unwrap_err();
    assert!(err.contains("out of bounds"), "{err}");
}

#[test]
fn slow_inspections_are_cancelled_and_overruns_time_out() {
    let mut f = fixture();
    let release = with_synthetic(&mut f);
    // Cancelled through its notification.
    let id = f.ide.inspect_artifact(&write(&f, "s.lib", "slow")).unwrap();
    until(&mut f.ide, "the start", |ide| {
        matches!(ide.artifact(id).unwrap().view, ArtifactView::Inspecting)
    });
    let note = f
        .ide
        .notifications_since(0)
        .changed
        .iter()
        .find(|n| n.title == "Inspecting s.lib")
        .map(|n| n.id)
        .unwrap();
    f.ide.cancel_notification(note).unwrap();
    assert_eq!(settled(&mut f.ide, id), ArtifactView::Cancelled);
    // The command reports nothing left to cancel.
    assert!(f.ide.execute_command("artifact.cancel", None).is_err());

    // A provider that ignores its budget is abandoned at the deadline.
    f.ide.set_artifact_limits(Limits {
        time: Duration::from_millis(100),
        ..Limits::default()
    });
    let started = Instant::now();
    let id = f.ide.inspect_artifact(&write(&f, "h.lib", "hang")).unwrap();
    let why = failure(&mut f.ide, id);
    assert!(why.contains("too long"), "{why}");
    assert!(started.elapsed() < Duration::from_secs(10));
    release.store(true, Ordering::SeqCst);
}

#[test]
fn mapped_and_unmapped_lines_navigate_through_the_workspace() {
    let mut f = fixture();
    with_synthetic(&mut f);
    let source = f.root.join("src/main/java/com/acme/Lib.java");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, "package com.acme;\n\nclass Lib {}\n").unwrap();
    let id = f.ide.inspect_artifact(&write(&f, "lib.syn", "ok")).unwrap();
    ready(&mut f.ide, id);
    let doc = document(&mut f.ide, id, "Lib.decompiled").unwrap();
    assert_eq!(doc.provenance, Provenance::Decompiled);
    assert_eq!(
        f.ide.artifact_target(id, "Lib.decompiled", 1).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 3
        }
    );
    assert_eq!(
        f.ide.artifact_target(id, "Lib.decompiled", 2).unwrap(),
        ArtifactTarget::Document {
            key: "Lib.decompiled".into(),
            line: 4
        }
    );
    assert!(matches!(
        f.ide.artifact_target(id, "Lib.decompiled", 3).unwrap(),
        ArtifactTarget::Unmapped(why) if why.contains("Missing.java")
    ));
    assert_eq!(
        f.ide.artifact_target(id, "Lib.decompiled", 4).unwrap(),
        ArtifactTarget::Unmapped("only some lines carry debug information".into())
    );
}

#[test]
fn ai_context_needs_sharing_and_labels_decompiled_text() {
    let mut f = fixture();
    with_synthetic(&mut f);
    let id = f.ide.inspect_artifact(&write(&f, "lib.syn", "ok")).unwrap();
    ready(&mut f.ide, id);
    document(&mut f.ide, id, "Lib.decompiled").unwrap();
    let request = ContextRequest::Artifact {
        artifact: id.0,
        document: Some("Lib.decompiled".into()),
    };
    f.ide.set_workspace_sharing(false).unwrap();
    let denied = f.ide.ai_context(&request);
    assert!(matches!(denied, Err(HostError::Denied(_))), "{denied:?}");
    f.ide.set_workspace_sharing(true).unwrap();
    let item = f.ide.ai_context(&request).unwrap();
    assert!(
        item.text
            .starts_with("[decompiled: not the original source text from lib.syn]"),
        "{}",
        item.text
    );
    assert!(item.text.contains("return 1;"));
    let summary = f
        .ide
        .ai_context(&ContextRequest::Artifact {
            artifact: id.0,
            document: None,
        })
        .unwrap();
    assert!(summary.text.contains("class Lib"), "{}", summary.text);
}

#[test]
fn restricting_the_folder_closes_its_artifacts() {
    let mut f = fixture();
    let path = f.root.join("app.jar");
    fs::write(&path, jar("1.0")).unwrap();
    let id = f.ide.inspect_artifact(&path).unwrap();
    ready(&mut f.ide, id);
    // Removing the folder drops what was read from it.
    let other = f.root.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    f.ide.open_workspace(&other).unwrap();
    assert!(f.ide.artifact(id).is_none());
    assert!(f.ide.inspect_artifact(&path).is_err());
}

#[test]
fn a_tool_document_needs_trust_and_the_tool() {
    let mut f = fixture();
    with_synthetic(&mut f);
    let id = f
        .ide
        .inspect_artifact(&write(&f, "lib.syn", "tool"))
        .unwrap();
    ready(&mut f.ide, id);
    // Untrusted: no program runs, and the reason is shown on the document.
    let why = document(&mut f.ide, id, "Lib.tool").unwrap_err();
    assert!(why.contains("runs a program"), "{why}");
    f.ide.set_workspace_trust(true).unwrap();
    // Trusted, but the toolchain service cannot find the tool: what it is
    // and how to get it.
    let why = document(&mut f.ide, id, "Lib.tool").unwrap_err();
    assert!(
        why.starts_with("The absent tool is not installed."),
        "{why}"
    );
    assert!(why.contains("sorite-test-absent-tool"), "{why}");
}

// .NET assemblies through the bundled inspector (Phase 3 022). The
// fixture was built with `PathMap` to `/src/fixture`, so the recorded
// source path is found in the workspace by its trailing parts.

fn dotnet_fixture(name: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/languages/dotnet/tests/fixtures/assembly")
            .join(name),
    )
    .unwrap()
}

#[test]
fn a_dotnet_assembly_reads_its_pdb_and_navigates_both_ways() {
    let mut f = fixture();
    let bin = f.root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("Fix.dll"), dotnet_fixture("portable/Fix.dll")).unwrap();
    fs::write(bin.join("Fix.pdb"), dotnet_fixture("portable/Fix.pdb")).unwrap();
    let source = f.root.join("src/Lib.cs");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, dotnet_fixture("Lib.cs")).unwrap();

    let id = f.ide.inspect_artifact(&bin.join("Fix.dll")).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert_eq!(inspection.kind, ".NET assembly");
    assert!(
        inspection
            .summary
            .contains(&("Symbols".to_owned(), "portable PDB".to_owned())),
        "{:?}",
        inspection.summary
    );

    // IL to source: the `add` of `int sum = a + b;` (line 14).
    let key = "il/Acme.Tools.Calculator";
    let il = document(&mut f.ide, id, key).unwrap();
    assert_eq!(il.provenance, Provenance::Disassembled);
    let add = il
        .text
        .lines()
        .position(|l| l.trim_end().ends_with(": add"))
        .unwrap_or_else(|| panic!("no add in\n{}", il.text)) as u32
        + 1;
    assert_eq!(
        f.ide.artifact_target(id, key, add).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 14
        }
    );

    // Source to IL: line 14 leads back to the IL of that statement.
    let lines = f.ide.artifact_lines_for_source(&source, 14);
    assert!(
        lines
            .iter()
            .any(|l| l.artifact == id && l.document == key && l.exact && l.line <= add),
        "{lines:?}"
    );
    // A line without code (a brace) finds the nearest earlier statement.
    let nearest = f.ide.artifact_lines_for_source(&source, 18);
    assert!(nearest.iter().all(|l| !l.exact), "{nearest:?}");
    assert!(!nearest.is_empty());
    // Another file with the same name elsewhere is not this source.
    let other = f.root.join("other/Lib.cs");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "// another").unwrap();
    assert!(f.ide.artifact_lines_for_source(&other, 14).is_empty());

    // Go to a definition inside the compiled dependency.
    let found = f.ide.find_artifact_symbol("Calculator");
    let &(artifact, index) = found.first().expect("Calculator is a symbol");
    assert_eq!(artifact, id);
    assert!(matches!(
        f.ide.artifact_symbol_target(id, index).unwrap(),
        ArtifactTarget::Document { key: k, .. } if k == key
    ));
    assert!(f.ide.find_artifact_symbol("Calc").is_empty());
}

#[test]
fn a_dotnet_assembly_without_or_with_a_foreign_pdb_still_shows_il() {
    let mut f = fixture();
    // No PDB beside it.
    let lone = f.root.join("lone");
    fs::create_dir_all(&lone).unwrap();
    fs::write(lone.join("Fix.dll"), dotnet_fixture("portable/Fix.dll")).unwrap();
    let id = f.ide.inspect_artifact(&lone.join("Fix.dll")).unwrap();
    ready(&mut f.ide, id);
    let il = document(&mut f.ide, id, "il/Acme.Tools.Calculator").unwrap();
    assert!(il.mappings.is_empty());
    assert!(il.unmapped.is_some());

    // A PDB from another build (the embedded fixture's GUID differs) is
    // refused, with a warning, never used for wrong lines.
    let mixed = f.root.join("mixed");
    fs::create_dir_all(&mixed).unwrap();
    fs::write(mixed.join("Fix.dll"), dotnet_fixture("portable/Fix.dll")).unwrap();
    let foreign = {
        // The PDB id starts with the GUID the DLL's CodeView record names:
        // change one byte of it.
        let mut pdb = dotnet_fixture("portable/Fix.pdb");
        let dll = dotnet_fixture("portable/Fix.dll");
        let rsds = dll.windows(4).position(|w| w == b"RSDS").unwrap();
        let guid = &dll[rsds + 4..rsds + 20];
        let at = pdb.windows(16).position(|w| w == guid).unwrap();
        pdb[at] ^= 0xff;
        pdb
    };
    fs::write(mixed.join("Fix.pdb"), foreign).unwrap();
    let id = f.ide.inspect_artifact(&mixed.join("Fix.dll")).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert!(
        inspection
            .warnings
            .iter()
            .any(|w| w.contains("another build")),
        "{:?}",
        inspection.warnings
    );
    let il = document(&mut f.ide, id, "il/Acme.Tools.Calculator").unwrap();
    assert!(il.mappings.is_empty());
}

// Java classes through the bundled inspector (Phase 3 023): a JAR built
// from `Cart.java`, whose classes record `com/acme/shop/Cart.java`.

fn java_fixture(name: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/languages/java/tests/fixtures/bytecode")
            .join(name),
    )
    .unwrap()
}

#[test]
fn a_jar_navigates_bytecode_to_source_and_back() {
    let mut f = fixture();
    let jar = f.root.join("libs/shop.jar");
    fs::create_dir_all(jar.parent().unwrap()).unwrap();
    fs::write(&jar, java_fixture("shop.jar")).unwrap();
    let source = f.root.join("src/main/java/com/acme/shop/Cart.java");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, java_fixture("src/com/acme/shop/Cart.java")).unwrap();

    let id = f.ide.inspect_artifact(&jar).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert_eq!(
        f.ide.artifact(id).unwrap().provider.as_ref().unwrap().0,
        "sorite.java/bytecode"
    );
    assert!(
        inspection
            .summary
            .contains(&("Classes".to_owned(), "4".to_owned()))
    );

    let key = "bytecode/com/acme/shop/Cart.class";
    let doc = document(&mut f.ide, id, key).unwrap();
    assert_eq!(doc.provenance, Provenance::Disassembled);
    let idiv = doc.text.lines().position(|l| l.contains(": idiv")).unwrap() as u32 + 1;
    assert_eq!(
        f.ide.artifact_target(id, key, idiv).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 20
        }
    );
    let back = f.ide.artifact_lines_for_source(&source, 20);
    assert!(
        back.iter()
            .any(|l| l.artifact == id && l.document == key && l.exact && l.line <= idiv),
        "{back:?}"
    );

    // Go to definition into the dependency: a method by its trailing name.
    let found = f.ide.find_artifact_symbol("Cart.safeDivide");
    let &(artifact, index) = found.first().expect("a symbol");
    assert_eq!(artifact, id);
    let ArtifactTarget::Document { key: k, line } =
        f.ide.artifact_symbol_target(id, index).unwrap()
    else {
        panic!("the method leads to its bytecode");
    };
    assert_eq!(k, key);
    let header = document(&mut f.ide, id, key)
        .unwrap()
        .text
        .lines()
        .nth(line as usize - 1)
        .unwrap()
        .to_owned();
    assert!(header.contains("int safeDivide(int, int)"), "{header}");

    // Decompiled Java needs trust before any tool runs.
    let why = document(&mut f.ide, id, "java/com/acme/shop/Cart.class").unwrap_err();
    assert!(why.contains("runs a program"), "{why}");
}

#[test]
fn a_class_without_debug_data_is_unmapped_with_the_reason() {
    let mut f = fixture();
    let class = f.root.join("Cart.class");
    fs::write(&class, java_fixture("Cart-nodebug.class")).unwrap();
    let id = f.ide.inspect_artifact(&class).unwrap();
    ready(&mut f.ide, id);
    let doc = document(&mut f.ide, id, "bytecode/Cart.class").unwrap();
    let line = doc.text.lines().position(|l| l.contains(": idiv")).unwrap() as u32 + 1;
    assert!(matches!(
        f.ide.artifact_target(id, "bytecode/Cart.class", line).unwrap(),
        ArtifactTarget::Unmapped(why) if why.contains("no source file")
    ));
}

// Native binaries through the built-in inspector (Phase 3 024).

fn native_fixture(name: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../ide-artifacts-native/tests/fixtures")
            .join(name),
    )
    .unwrap()
}

#[test]
fn a_native_executable_navigates_assembly_source_and_debugger_addresses() {
    let mut f = fixture();
    let exe = f.root.join("build/shapes");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, native_fixture("shapes-x64-debug")).unwrap();
    // The build recorded `/src/shapes/src/shapes.cpp`; the workspace has
    // it under `src/`.
    let source = f.root.join("src/shapes.cpp");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, native_fixture("src/shapes.cpp")).unwrap();

    let id = f.ide.inspect_artifact(&exe).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert_eq!(
        f.ide.artifact(id).unwrap().provider.as_ref().unwrap().0,
        "sorite.artifacts/native"
    );
    let found = f
        .ide
        .find_artifact_symbol("shapes::area(shapes::Rect const&)");
    let &(_, index) = found.first().unwrap();
    let ArtifactTarget::Document { key, .. } = f.ide.artifact_symbol_target(id, index).unwrap()
    else {
        panic!("a function leads to its assembly");
    };
    let range = inspection
        .ranges
        .iter()
        .find(|r| r.document == key)
        .unwrap()
        .clone();

    // The debugger's instruction pointer: the document first, then the
    // line once it is open.
    let inside = range.start + 4;
    assert_eq!(
        f.ide.artifact_address(id, inside),
        Some((key.clone(), None))
    );
    let doc = document(&mut f.ide, id, &key).unwrap();
    let (_, line) = f.ide.artifact_address(id, inside).unwrap();
    let line = line.unwrap();
    assert!(
        doc.text
            .lines()
            .nth(line as usize - 1)
            .unwrap()
            .starts_with("0x")
    );
    assert!(f.ide.artifact_address(id, 0).is_none());

    // Assembly to source and back.
    let imul = doc.text.lines().position(|l| l.contains("imul")).unwrap() as u32 + 1;
    assert_eq!(
        f.ide.artifact_target(id, &key, imul).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 11
        }
    );
    let back = f.ide.artifact_lines_for_source(&source, 11);
    assert!(
        back.iter().any(|l| l.document == key && l.exact),
        "{back:?}"
    );
    // The file is never changed.
    assert_eq!(fs::read(&exe).unwrap(), native_fixture("shapes-x64-debug"));
}

// Compiler listings (Phase 3 024): rustc runs only with trust, writes the
// listing to its output, and the listing navigates like an artifact.

const LISTED: &str = "pub fn square(x: u64) -> u64 {\n    x.wrapping_mul(x)\n}\n\n#[inline(never)]\npub fn total(values: &[u64]) -> u64 {\n    let mut sum = 0u64;\n    for v in values {\n        sum = sum.wrapping_add(square(*v));\n    }\n    sum\n}\n";

/// The `rustc` that runs this test's build (on `PATH`), chosen
/// explicitly: a machine may have several, and the service picks none
/// of equally good ones.
fn pick_rustc(ide: &mut Ide) {
    let name = if cfg!(windows) { "rustc.exe" } else { "rustc" };
    let found = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .expect("rustc on PATH");
    ide.set_tool_override("rustc", Some(&found)).unwrap();
}

#[test]
fn a_rust_listing_compiles_with_trust_and_maps_to_its_source() {
    use ide_core::artifacts::{BuildProfile, ListingRequest};
    let mut f = fixture();
    let source = f.root.join("src/lib.rs");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, LISTED).unwrap();
    fs::write(
        f.root.join("Cargo.toml"),
        "[package]\nname = \"listed\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let kinds: Vec<String> = f
        .ide
        .listing_kinds(&source)
        .into_iter()
        .map(|k| k.id)
        .collect();
    assert_eq!(kinds, ["assembly", "llvm-ir", "mir"]);
    let debug = ListingRequest::new("assembly", BuildProfile::Debug);
    // Untrusted: the compiler does not run.
    let why = f.ide.generate_listing(&source, debug.clone()).unwrap_err();
    assert!(why.contains("making a listing runs rustc"), "{why}");
    // C has no MIR; other files have no listings.
    let c = f.root.join("a.c");
    fs::write(&c, "int f(void) { return 1; }\n").unwrap();
    let mir = ListingRequest::new("mir", BuildProfile::Debug);
    assert!(f.ide.generate_listing(&c, mir.clone()).is_err());
    assert!(f.ide.listing_kinds(&f.root.join("Cargo.toml")).is_empty());

    f.ide.set_workspace_trust(true).unwrap();
    pick_rustc(&mut f.ide);
    let id = f.ide.generate_listing(&source, debug.clone()).unwrap();
    let inspection = ready(&mut f.ide, id);
    let entry = f.ide.artifact(id).unwrap();
    assert_eq!(entry.listing, Some(debug));
    assert_eq!(
        entry.provider.as_ref().unwrap().0,
        "sorite.artifacts/compiler"
    );
    let doc = match entry.document("listing") {
        Some(DocumentView::Ready(doc)) => Arc::clone(doc),
        other => panic!("no listing: {other:?}"),
    };
    assert_eq!(doc.provenance, Provenance::Generated);
    assert!(
        inspection.symbols.iter().any(|s| s.name.ends_with("total")),
        "{:?}",
        inspection.symbols
    );
    // A listing line of `sum = sum.wrapping_add(...)` leads to line 9, and
    // line 9 leads back into the listing.
    let back = f.ide.artifact_lines_for_source(&source, 9);
    let line = back
        .iter()
        .find(|l| l.artifact == id && l.exact)
        .unwrap_or_else(|| panic!("{back:?}"))
        .line;
    assert_eq!(
        f.ide.artifact_target(id, "listing", line).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 9
        }
    );
    // The source is never changed and nothing is written beside it.
    assert_eq!(fs::read_to_string(&source).unwrap(), LISTED);
    let mut names: Vec<_> = fs::read_dir(f.root.join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["lib.rs"]);

    // Release beside debug: optimisation changes the functions.
    let release = ListingRequest::new("assembly", BuildProfile::Release);
    let optimised = f.ide.generate_listing(&source, release).unwrap();
    assert_ne!(optimised, id);
    ready(&mut f.ide, optimised);
    let changes = f.ide.compare_listings(id, optimised).unwrap();
    assert!(!changes.is_empty());
    // MIR has no per-line source.
    let mir_id = f.ide.generate_listing(&source, mir).unwrap();
    ready(&mut f.ide, mir_id);
    let mir_doc = match f.ide.artifact(mir_id).unwrap().document("listing") {
        Some(DocumentView::Ready(doc)) => Arc::clone(doc),
        other => panic!("no MIR: {other:?}"),
    };
    assert!(mir_doc.text.contains("fn total("), "{}", mir_doc.text);
    assert!(f.ide.compare_listings(id, mir_id).is_err());

    // A change to the source makes the listing stale; refreshing compiles
    // it again.
    fs::write(&source, format!("{LISTED}\npub fn more() -> u8 {{ 7 }}\n")).unwrap();
    until(&mut f.ide, "staleness", |ide| {
        ide.artifact(id).unwrap().stale
    });
    f.ide.refresh_artifact(id).unwrap();
    let again = ready(&mut f.ide, id);
    assert!(!f.ide.artifact(id).unwrap().stale);
    assert!(again.symbols.iter().any(|s| s.name.ends_with("more")));
}

#[test]
fn a_failing_compile_shows_the_compiler_error() {
    use ide_core::artifacts::{BuildProfile, ListingRequest};
    let mut f = fixture();
    let source = f.root.join("broken.rs");
    fs::write(&source, "pub fn f() -> u8 { \"no\" }\n").unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    pick_rustc(&mut f.ide);
    let id = f
        .ide
        .generate_listing(
            &source,
            ListingRequest::new("assembly", BuildProfile::Debug),
        )
        .unwrap();
    let why = failure(&mut f.ide, id);
    assert!(why.contains("rustc failed"), "{why}");
}

// Python bytecode (Phase 3 025): the interpreter's own compile() and dis.
// The module imports a missing module and writes a sentinel at import
// time; neither happens.

const PYTHON_MODULE: &str = "import sentinel_never_imported\nopen(\"SENTINEL\", \"w\").write(\"ran\")\n\n\nclass Cart:\n    def total(self, items):\n        s = 0\n        for i in items:\n            s += i * 2\n        return s\n";

/// The Python 3 on `PATH`, chosen explicitly (several may fit).
fn pick_python(ide: &mut Ide) -> bool {
    let names: &[&str] = if cfg!(windows) {
        &["python.exe", "python3.exe"]
    } else {
        &["python3", "python"]
    };
    let found = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file());
    match found {
        Some(path) => {
            ide.set_tool_override("python", Some(&path)).unwrap();
            true
        }
        None => false,
    }
}

#[test]
fn python_bytecode_is_listed_without_importing_or_running_the_module() {
    use ide_core::artifacts::{BuildProfile, ListingRequest};
    let mut f = fixture();
    let source = f.root.join("shop/cart.py");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, PYTHON_MODULE).unwrap();
    let kinds: Vec<String> = f
        .ide
        .listing_kinds(&source)
        .into_iter()
        .map(|k| k.id)
        .collect();
    assert_eq!(kinds, ["bytecode"]);
    let request = ListingRequest::new("bytecode", BuildProfile::Debug);
    let why = f
        .ide
        .generate_listing(&source, request.clone())
        .unwrap_err();
    assert!(why.contains("making a listing runs python"), "{why}");
    f.ide.set_workspace_trust(true).unwrap();
    if !pick_python(&mut f.ide) {
        eprintln!("skipped: no Python on PATH");
        return;
    }
    let id = f.ide.generate_listing(&source, request).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert_eq!(
        f.ide.artifact(id).unwrap().provider.as_ref().unwrap().0,
        "sorite.python/bytecode"
    );
    assert!(
        inspection
            .summary
            .iter()
            .any(|(k, v)| k == "Python version" && v.starts_with('3')),
        "{:?}",
        inspection.summary
    );
    let names: Vec<&str> = inspection.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(
        names.contains(&"<module>") && names.iter().any(|n| n.ends_with("total")),
        "{names:?}"
    );
    // `s += i * 2` (line 9) both ways.
    let back = f.ide.artifact_lines_for_source(&source, 9);
    let line = back
        .iter()
        .find(|l| l.artifact == id && l.exact)
        .unwrap_or_else(|| panic!("{back:?}"))
        .line;
    assert_eq!(
        f.ide.artifact_target(id, "listing", line).unwrap(),
        ArtifactTarget::Source {
            path: source.clone(),
            line: 9
        }
    );
    // Nothing ran: no sentinel anywhere, no bytecode cache written.
    for dir in [f.root.clone(), f.root.join("shop")] {
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|n| n == "SENTINEL" || n == "__pycache__"),
            "{names:?}"
        );
    }
}

#[test]
fn a_pyc_of_another_python_version_is_refused_with_the_reason() {
    use ide_core::artifacts::{BuildProfile, ListingRequest};
    let mut f = fixture();
    let pyc = f.root.join("old.pyc");
    // Python 2.7's magic number, then a header and garbage.
    let mut bytes = vec![0x03, 0xf3, 0x0d, 0x0a];
    bytes.extend_from_slice(&[0; 12]);
    bytes.extend_from_slice(b"not marshal data");
    fs::write(&pyc, bytes).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    if !pick_python(&mut f.ide) {
        eprintln!("skipped: no Python on PATH");
        return;
    }
    let id = f
        .ide
        .generate_listing(&pyc, ListingRequest::new("bytecode", BuildProfile::Debug))
        .unwrap();
    let why = failure(&mut f.ide, id);
    assert!(why.contains("compiled by another Python version"), "{why}");
}

// Generated JavaScript (Phase 3 025): the map's `../src/cart.ts` is
// relative to the generated file, which is where the host looks first.

fn generated_fixture(name: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/languages/javascript/tests/fixtures/generated")
            .join(name),
    )
    .unwrap()
}

#[test]
fn generated_javascript_navigates_to_its_typescript_and_back() {
    let mut f = fixture();
    for name in ["src/cart.ts", "out/cart.js", "out/cart.js.map"] {
        let path = f.root.join("web").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, generated_fixture(name)).unwrap();
    }
    let ts = f.root.join("web/src/cart.ts");
    let id = f
        .ide
        .inspect_artifact(&f.root.join("web/out/cart.js"))
        .unwrap();
    ready(&mut f.ide, id);
    assert_eq!(
        f.ide.artifact(id).unwrap().provider.as_ref().unwrap().0,
        "sorite.javascript/generated"
    );
    let js = document(&mut f.ide, id, "generated").unwrap();
    let generated = js
        .text
        .lines()
        .position(|l| l.contains("sum += line.quantity"))
        .unwrap() as u32
        + 1;
    let original = String::from_utf8(generated_fixture("src/cart.ts"))
        .unwrap()
        .lines()
        .position(|l| l.contains("sum += line.quantity"))
        .unwrap() as u32
        + 1;
    assert_eq!(
        f.ide.artifact_target(id, "generated", generated).unwrap(),
        ArtifactTarget::Source {
            path: ts.clone(),
            line: original
        }
    );
    let back = f.ide.artifact_lines_for_source(&ts, original);
    assert!(
        back.iter()
            .any(|l| l.artifact == id && l.exact && l.line == generated),
        "{back:?}"
    );
}

/// A saved PostgreSQL plan goes to `sorite.sql/plan` through the ordinary
/// inspect path (language extensions and inspectors plan, A-2); a JSON file
/// that is not a plan is not taken by it.
#[test]
fn a_saved_execution_plan_is_inspected_by_the_sql_module() {
    let mut f = fixture();
    let plan = fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../extensions/languages/sql/tests/fixtures/pg16-analyze-misestimate.json"
    ))
    .unwrap();
    let path = f.root.join("slow-query.json");
    fs::write(&path, plan).unwrap();
    let id = f.ide.inspect_artifact(&path).unwrap();
    let inspection = ready(&mut f.ide, id);
    assert_eq!(inspection.kind, "PostgreSQL execution plan");
    assert_eq!(
        f.ide.artifact(id).unwrap().provider.as_ref().unwrap().0,
        "sorite.sql/plan"
    );
    let findings = document(&mut f.ide, id, "findings").unwrap();
    assert!(
        findings.text.contains("Row estimates off by 10×"),
        "{}",
        findings.text
    );

    let other = f.root.join("data.json");
    fs::write(&other, r#"{"name": "not a plan"}"#).unwrap();
    let id = f.ide.inspect_artifact(&other).unwrap();
    let _ = settled(&mut f.ide, id);
    assert_ne!(
        f.ide
            .artifact(id)
            .unwrap()
            .provider
            .as_ref()
            .map(|p| p.0.as_str()),
        Some("sorite.sql/plan")
    );
}

/// Until 2027-01-01 a session began with the inspectors of every bundled
/// module, also of those that were off in the settings, until the first
/// change of any extension.
#[test]
fn what_is_off_in_the_settings_has_no_inspectors_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let session = || Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    let listed = |ide: &Ide, module: &str| {
        let providers = ide.artifact_providers();
        providers.iter().any(|(id, _)| id.starts_with(module))
    };
    let mut ide = session();
    assert!(listed(&ide, "sorite.java/"));
    // Off until it is switched on.
    assert!(!listed(&ide, "sorite.image-inspector/"));
    ide.set_extension_enabled("sorite.java", false).unwrap();
    assert!(!listed(&ide, "sorite.java/"));
    drop(ide);
    let ide = session();
    assert!(!listed(&ide, "sorite.java/") && listed(&ide, "sorite.csharp/"));
}
