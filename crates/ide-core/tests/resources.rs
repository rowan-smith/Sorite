//! Phase 3 task 004: file and folder operations as checked, undoable
//! transactions. Ordered steps that depend on each other, no overwriting,
//! unsaved-buffer protection, a disk change during review, a failure
//! midway with a partial result that undo reverses, and links never
//! followed.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::lsp::lsp_types;
use ide_core::resources::{MAX_KEPT_FILE, MAX_WRITTEN, ResourceOp, ResourceTxnId};
use ide_core::text::EditCommand;
use ide_core::transaction::{Conflict, EditProposal, ProposalSource};
use ide_core::{BackgroundLimits, Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src/deep")).unwrap();
    fs::write(root.join("src/a.txt"), "a\n").unwrap();
    fs::write(root.join("src/deep/b.txt"), "b\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    // One worker, so a test can hold it while it changes the disk.
    options.background = BackgroundLimits {
        workers: 1,
        ..BackgroundLimits::default()
    };
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        base,
        root,
        ide,
    }
}

impl Fixture {
    fn finish(&mut self, id: ResourceTxnId) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut notices = Vec::new();
        loop {
            for e in self.ide.poll(Instant::now()) {
                if let ide_core::IdeEvent::Notice(n) = e {
                    notices.push(n.text().to_owned());
                }
            }
            for e in self.ide.wait_for_background(Duration::from_millis(10)) {
                if let ide_core::IdeEvent::Notice(n) = e {
                    notices.push(n.text().to_owned());
                }
            }
            let record = self
                .ide
                .resource_transactions()
                .iter()
                .find(|r| r.id == id)
                .unwrap();
            if !record.running {
                return notices;
            }
            assert!(Instant::now() < deadline, "timed out");
        }
    }

    fn record(&self, id: ResourceTxnId) -> ide_core::resources::ResourceRecord {
        self.ide
            .resource_transactions()
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .unwrap()
    }
}

#[test]
fn ordered_steps_run_documents_follow_and_undo_reverses_everything() {
    let mut f = fixture();
    let src = f.root.join("src");
    let a = src.join("a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    f.ide.edit(doc, EditCommand::Insert("unsaved ".into()));
    let lib = f.root.join("lib");
    let ops = vec![
        ResourceOp::CreateFolder { path: lib.clone() },
        ResourceOp::CreateFile {
            path: lib.join("new.txt"),
        },
        // Moving a file with unsaved edits is fine: the buffer follows.
        ResourceOp::Move {
            from: a.clone(),
            to: lib.join("a.txt"),
        },
        ResourceOp::Copy {
            from: src.join("deep"),
            to: lib.join("deep"),
        },
    ];
    let preview = f.ide.preview_resources(&ops).unwrap();
    assert_eq!(preview[2].documents, 1);
    assert!(!lib.exists(), "a preview changes nothing");
    let id = f
        .ide
        .apply_resources("Reorganise", &ops, Some(&preview))
        .unwrap();
    f.finish(id);
    let record = f.record(id);
    assert_eq!((record.completed, record.failed.clone()), (4, None));
    assert!(lib.join("new.txt").is_file());
    assert_eq!(fs::read_to_string(lib.join("deep/b.txt")).unwrap(), "b\n");
    assert!(src.join("deep/b.txt").is_file(), "a copy keeps the source");
    let moved = f.ide.document(doc).unwrap();
    assert_eq!(moved.path, lib.join("a.txt"));
    assert_eq!(moved.text.text(), "unsaved a\n", "unsaved edits kept");

    assert!(record.undoable());
    f.ide.undo_resources(id).unwrap();
    f.finish(id);
    assert!(f.record(id).undone);
    assert!(!lib.exists(), "created folder, file and copy removed");
    assert_eq!(f.ide.document(doc).unwrap().path, a, "moved back");
    assert_eq!(fs::read_to_string(&a).unwrap(), "a\n");
}

#[test]
fn nothing_is_overwritten_unsaved_buffers_are_protected_and_paths_checked() {
    let mut f = fixture();
    let src = f.root.join("src");
    let a = src.join("a.txt");
    let b = src.join("deep/b.txt");
    let exists = |ops: Vec<ResourceOp>, ide: &Ide| ide.preview_resources(&ops).unwrap_err();
    // Onto an existing entry, or one an earlier step creates.
    let c = exists(
        vec![ResourceOp::Copy {
            from: a.clone(),
            to: b.clone(),
        }],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::Exists(_)), "{c:?}");
    let c = exists(
        vec![
            ResourceOp::CreateFile {
                path: src.join("n.txt"),
            },
            ResourceOp::Copy {
                from: a.clone(),
                to: src.join("n.txt"),
            },
        ],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::Exists(_)), "{c:?}");
    // A step may use what an earlier one created, but not what one removed.
    assert!(
        f.ide
            .preview_resources(&[
                ResourceOp::CreateFolder {
                    path: f.root.join("x"),
                },
                ResourceOp::Move {
                    from: a.clone(),
                    to: f.root.join("x/a.txt"),
                },
            ])
            .is_ok()
    );
    let c = exists(
        vec![
            ResourceOp::Delete {
                path: a.clone(),
                discard_unsaved: false,
            },
            ResourceOp::Copy {
                from: a.clone(),
                to: src.join("z.txt"),
            },
        ],
        &f.ide,
    );
    assert_eq!(c.len(), 1, "{c:?}");

    // Outside the workspace, a root itself, into itself.
    let outside = f.base.join("elsewhere.txt");
    let c = exists(
        vec![ResourceOp::Copy {
            from: a.clone(),
            to: outside,
        }],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::OutsideWorkspace(_)), "{c:?}");
    let c = exists(
        vec![ResourceOp::Delete {
            path: f.root.clone(),
            discard_unsaved: false,
        }],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::NotRegular { .. }), "{c:?}");
    let c = exists(
        vec![ResourceOp::Copy {
            from: src.clone(),
            to: src.join("deep/again"),
        }],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::NotRegular { .. }), "{c:?}");

    // Unsaved: deleting refuses unless discarded; copying refuses.
    let doc = f.ide.open_file(&a).unwrap();
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    let delete = |discard| ResourceOp::Delete {
        path: src.clone(),
        discard_unsaved: discard,
    };
    let c = exists(vec![delete(false)], &f.ide);
    assert!(matches!(c[0], Conflict::Unsaved(_)), "{c:?}");
    let c = exists(
        vec![ResourceOp::Copy {
            from: a.clone(),
            to: src.join("copy.txt"),
        }],
        &f.ide,
    );
    assert!(matches!(c[0], Conflict::Unsaved(_)), "{c:?}");
    let id = f
        .ide
        .apply_resources("Delete", &[delete(true)], None)
        .unwrap();
    f.finish(id);
    assert!(!src.exists());
    assert!(f.ide.document(doc).is_none(), "closed with the folder");
    assert!(
        !f.record(id).undoable(),
        "a deletion cannot be undone from disk"
    );
}

#[test]
fn a_disk_change_during_review_is_refused() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let ops = vec![ResourceOp::Move {
        from: a.clone(),
        to: f.root.join("a.txt"),
    }];
    let reviewed = f.ide.preview_resources(&ops).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&a, "changed meanwhile, longer\n").unwrap();
    let c = f
        .ide
        .apply_resources("Move", &ops, Some(&reviewed))
        .unwrap_err();
    assert!(matches!(c[0], Conflict::Stale(_)), "{c:?}");
    assert!(a.exists(), "nothing ran");
}

#[test]
fn a_failure_midway_keeps_completed_steps_reports_them_and_undo_reverts_them() {
    let mut f = fixture();
    let src = f.root.join("src");
    let a = src.join("a.txt");
    let ops = vec![
        ResourceOp::CreateFile {
            path: f.root.join("first.txt"),
        },
        ResourceOp::Move {
            from: a.clone(),
            to: f.root.join("a.txt"),
        },
        ResourceOp::CreateFile {
            path: f.root.join("third.txt"),
        },
    ];
    // Hold the only worker, then change the second step's source after
    // the check: the worker's own check catches it.
    f.ide.occupy_background_for_test(Duration::from_millis(300));
    let id = f.ide.apply_resources("Three steps", &ops, None).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&a, "changed after the check, longer\n").unwrap();
    let notices = f.finish(id);
    let record = f.record(id);
    assert_eq!(record.completed, 1);
    let (index, message) = record.failed.clone().unwrap();
    assert_eq!(index, 1);
    assert!(message.contains("changed since"), "{message}");
    assert!(
        notices.iter().any(|n| n.contains("step 2 of 3 failed")),
        "{notices:?}"
    );
    assert!(f.root.join("first.txt").exists());
    assert!(a.exists() && !f.root.join("third.txt").exists());

    f.ide.undo_resources(id).unwrap();
    f.finish(id);
    assert!(
        !f.root.join("first.txt").exists(),
        "completed step reverted"
    );
}

#[test]
fn undo_leaves_changed_results_alone_and_links_are_not_followed() {
    let mut f = fixture();
    let created = f.root.join("new.txt");
    let id = f
        .ide
        .apply_resources(
            "Create",
            &[ResourceOp::CreateFile {
                path: created.clone(),
            }],
            None,
        )
        .unwrap();
    f.finish(id);
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&created, "written by someone\n").unwrap();
    f.ide.undo_resources(id).unwrap();
    let notices = f.finish(id);
    assert!(created.exists(), "a changed file is never removed by undo");
    assert!(
        notices.iter().any(|n| n.contains("changed since")),
        "{notices:?}"
    );

    #[cfg(unix)]
    {
        let outside = f.base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "s").unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join("src/link")).unwrap();
        let to = ide_core::resources::duplicate_name(&f.root.join("src")).unwrap();
        assert_eq!(to, f.root.join("src copy"));
        let id = f
            .ide
            .apply_resources(
                "Duplicate",
                &[ResourceOp::Copy {
                    from: f.root.join("src"),
                    to: to.clone(),
                }],
                None,
            )
            .unwrap();
        f.finish(id);
        assert!(to.join("a.txt").is_file());
        assert!(
            fs::symlink_metadata(to.join("link")).is_err(),
            "the link is neither followed nor copied"
        );
        assert_eq!(
            ide_core::resources::duplicate_name(&f.root.join("src/a.txt")).unwrap(),
            f.root.join("src/a copy.txt")
        );
    }
}

/// A language server's rename that moves a file and edits it and another
/// file: the review shows both parts, text edits name files where they
/// are before the move, a disk change during review refuses everything,
/// and a matching review applies the edits, then moves the file with its
/// buffer following.
#[test]
fn reviewed_semantic_rename_edits_text_then_moves_the_file() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let b = f.root.join("src/deep/b.txt");
    let c = f.root.join("src/c.txt");
    let uri = |p: &std::path::Path| ide_core::languages::lsp::path_to_uri(p).unwrap();
    let edit = |text: &str| {
        lsp_types::OneOf::Left(lsp_types::TextEdit {
            range: lsp_types::Range::new(
                lsp_types::Position::new(0, 0),
                lsp_types::Position::new(0, 1),
            ),
            new_text: text.into(),
        })
    };
    let doc_edit = |p: &std::path::Path, text: &str| {
        lsp_types::DocumentChangeOperation::Edit(lsp_types::TextDocumentEdit {
            text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                uri: uri(p),
                version: None,
            },
            edits: vec![edit(text)],
        })
    };
    let workspace_edit = lsp_types::WorkspaceEdit {
        document_changes: Some(lsp_types::DocumentChanges::Operations(vec![
            doc_edit(&b, "B"),
            lsp_types::DocumentChangeOperation::Op(lsp_types::ResourceOp::Rename(
                lsp_types::RenameFile {
                    old_uri: uri(&a),
                    new_uri: uri(&c),
                    options: None,
                    annotation_id: None,
                },
            )),
            // Named by its new path; it is edited before the move.
            doc_edit(&c, "C"),
        ])),
        ..Default::default()
    };
    let proposal = f
        .ide
        .proposal_from_lsp("rust-analyzer", "Rename a", &workspace_edit)
        .unwrap();
    assert_eq!(proposal.changes.len(), 2);
    assert_eq!(
        proposal.resources,
        vec![ResourceOp::Move {
            from: a.clone(),
            to: c.clone()
        }]
    );
    let text = f.ide.preview_proposal(&proposal).unwrap();
    let ops = f.ide.preview_proposal_resources(&proposal).unwrap();
    assert_eq!(ops.len(), 1);
    // Without the reviewed operations nothing changes.
    assert!(
        f.ide
            .apply_reviewed(&proposal, &|_, _| true, &text)
            .is_err()
    );
    // The file changes on disk during the review: refused, nothing changes.
    fs::write(&a, "a changed\n").unwrap();
    assert!(
        f.ide
            .apply_reviewed_with_resources(&proposal, &|_, _| true, &text, &ops)
            .is_err()
    );
    assert!(f.ide.documents().next().is_none(), "nothing opened");
    assert_eq!(fs::read_to_string(&b).unwrap(), "b\n");
    // A fresh review applies.
    let text = f.ide.preview_proposal(&proposal).unwrap();
    let ops = f.ide.preview_proposal_resources(&proposal).unwrap();
    let (_, id) = f
        .ide
        .apply_reviewed_with_resources(&proposal, &|_, _| true, &text, &ops)
        .unwrap();
    f.finish(id.unwrap());
    assert!(!a.exists());
    let moved = f
        .ide
        .documents()
        .find(|d| d.path == c)
        .expect("the edited buffer followed the move");
    assert_eq!(moved.text.text(), "C changed\n");
    assert!(moved.is_dirty(), "edits stay unsaved for the user to save");
}

/// Writing the whole text of a file (P4E-065): new or in place of one that
/// is there, never over unsaved edits, something that is no text, or a
/// link, and undone to what was there.
#[test]
fn a_whole_text_is_written_and_undone() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let new = f.root.join("src/new.txt");
    let write = |path: &PathBuf, text: &str| ResourceOp::Write {
        path: path.clone(),
        text: text.into(),
    };
    let doc = f.ide.open_file(&a).unwrap();
    let ops = [write(&a, "second\r\n"), write(&new, "fresh\n")];
    let id = f.ide.apply_resources("Write", &ops, None).unwrap();
    f.finish(id);
    assert_eq!(fs::read_to_string(&a).unwrap(), "second\r\n");
    assert_eq!(fs::read_to_string(&new).unwrap(), "fresh\n");
    // What is changed after it stays, and the rest is not undone then.
    fs::write(&new, "edited after\n").unwrap();
    f.ide.undo_resources(id).unwrap();
    f.finish(id);
    assert_eq!(fs::read_to_string(&new).unwrap(), "edited after\n");
    assert_eq!(fs::read_to_string(&a).unwrap(), "second\r\n");

    let id = f
        .ide
        .apply_resources("Write", &[write(&a, "third\n")], None)
        .unwrap();
    f.finish(id);
    f.ide.undo_resources(id).unwrap();
    f.finish(id);
    assert_eq!(fs::read_to_string(&a).unwrap(), "second\r\n");

    f.ide.edit(doc, EditCommand::Insert("unsaved".into()));
    let refused =
        |f: &mut Fixture, op: ResourceOp| f.ide.apply_resources("Write", &[op], None).unwrap_err();
    let c = refused(&mut f, write(&a, "x"));
    assert!(matches!(c[0], Conflict::Unsaved(_)), "{c:?}");
    let c = refused(&mut f, write(&new, &"x".repeat(MAX_WRITTEN as usize + 1)));
    assert!(matches!(c[0], Conflict::TooLarge(_)), "{c:?}");
    let (folder, outside) = (f.root.join("src"), f.base.join("outside.txt"));
    refused(&mut f, write(&folder, "x"));
    refused(&mut f, write(&outside, "x"));
    #[cfg(unix)]
    {
        let link = f.root.join("link.txt");
        std::os::unix::fs::symlink(f.base.join("target.txt"), &link).unwrap();
        refused(&mut f, write(&link, "x"));
        assert!(!f.base.join("target.txt").exists());
    }
    let bytes = f.root.join("bytes.bin");
    fs::write(&bytes, [0xff, 0xfe, 0]).unwrap();
    let id = f
        .ide
        .apply_resources("Write", &[write(&bytes, "x")], None)
        .unwrap();
    f.finish(id);
    let (_, why) = f.record(id).failed.clone().unwrap();
    assert!(why.contains("not a text file"), "{why}");
    assert_eq!(fs::read(&bytes).unwrap(), [0xff, 0xfe, 0]);
}

/// What a proposal deletes comes back, with its permissions, up to a size.
#[test]
fn a_deletion_of_a_proposal_is_undone_up_to_a_size() {
    let mut f = fixture();
    let (a, big) = (f.root.join("src/a.txt"), f.root.join("big.bin"));
    fs::File::create(&big)
        .unwrap()
        .set_len(MAX_KEPT_FILE + 1)
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&a, fs::Permissions::from_mode(0o750)).unwrap();
    }
    let was = fs::metadata(&a).unwrap().permissions();
    let delete = |path: &PathBuf| ResourceOp::Delete {
        path: path.clone(),
        discard_unsaved: false,
    };
    let proposal = EditProposal {
        title: "Delete both".into(),
        source: ProposalSource::User,
        explanation: String::new(),
        evidence: Vec::new(),
        changes: Vec::new(),
        resources: vec![delete(&a), delete(&big)],
        kind: Default::default(),
    };
    let steps = f.ide.preview_proposal_resources(&proposal).unwrap();
    f.ide
        .apply_reviewed_with_resources(&proposal, &|_, _| true, &[], &steps)
        .unwrap();
    let id = f.ide.resource_transactions().last().unwrap().id;
    f.finish(id);
    assert!(!a.exists() && !big.exists());
    f.ide.undo_resources(id).unwrap();
    f.finish(id);
    assert_eq!(fs::read_to_string(&a).unwrap(), "a\n");
    assert_eq!(fs::metadata(&a).unwrap().permissions(), was);
    assert!(!big.exists(), "too large to keep");
}
