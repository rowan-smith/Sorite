//! Font Inspector (P4E-038): font files through the core, as a frontend
//! uses them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::artifacts::{ArtifactId, ArtifactView, FontView, Inspection};
use ide_core::config::ConfigPaths;
use ide_core::font_files::{EXTENSION, SELECTION};
use ide_core::{Ide, IdeOptions};

struct Work {
    _dir: tempfile::TempDir,
    ide: Ide,
    root: PathBuf,
}

impl Work {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("work");
        fs::create_dir_all(&root).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/productivity/font-inspector/tests/fixtures");
        for name in ["boxes.ttf", "boxes.woff", "boxes.woff2", "both.ttc"] {
            fs::copy(from.join(name), root.join(name)).unwrap();
        }
        fs::write(root.join("text.ttf"), "not a font").unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self {
            _dir: dir,
            ide,
            root,
        }
    }

    fn until(&mut self, what: &str, ready: impl Fn(&Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ready(&self.ide) {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            self.ide.wait_for_background(Duration::from_millis(5));
            self.ide.poll(Instant::now());
        }
    }

    fn inspect(&mut self, name: &str) -> (ArtifactId, Result<Arc<Inspection>, String>) {
        let id = self.ide.inspect_artifact(&self.root.join(name)).unwrap();
        self.until(name, |ide| !ide.artifact(id).unwrap().busy());
        let view = self.ide.artifact(id).unwrap().view.clone();
        let found = match view {
            ArtifactView::Ready(found) => Ok(found),
            other => Err(format!("{other:?}")),
        };
        (id, found)
    }

    fn file(&mut self, id: ArtifactId, index: u32) -> Result<Arc<[u8]>, String> {
        self.ide.open_artifact_font(id, index)?;
        self.until("the font", |ide| {
            !matches!(
                ide.artifact(id).unwrap().font(index),
                Some(FontView::Loading)
            )
        });
        match self.ide.artifact(id).unwrap().font(index) {
            Some(FontView::Ready(file)) => Ok(Arc::clone(file)),
            other => Err(format!("{other:?}")),
        }
    }
}

#[test]
fn a_font_opens_while_the_extension_is_on() {
    let mut w = Work::new();
    for (name, opens) in [("boxes.ttf", true), ("A.WOFF2", true), ("a.txt", false)] {
        assert_eq!(w.ide.opens_as_font(&w.root.join(name)), opens, "{name}");
    }
    assert!(!w.ide.opens_as_font(Path::new("/elsewhere/a.ttf")));
    assert!(w.ide.commands().get(SELECTION).is_some());
    let before = w.ide.notifications_since(0).live.len();
    let (id, found) = w.inspect("boxes.ttf");
    assert_eq!(found.unwrap().fonts[0].family, "Sorite Boxes");
    // It opens like a text.
    assert_eq!(w.ide.notifications_since(0).live.len(), before);
    w.file(id, 0).unwrap();

    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!w.ide.opens_as_font(&w.root.join("boxes.ttf")));
    assert!(w.ide.commands().get(SELECTION).is_none());
    let entry = w.ide.artifact(id).unwrap();
    assert!(entry.inspection().is_none() && entry.font(0).is_none());
    assert!(w.ide.open_artifact_font(id, 0).is_err());
    let left = w.ide.artifact_providers();
    assert!(left.iter().all(|(p, _)| !p.starts_with(EXTENSION)));
}

#[test]
fn the_file_to_draw_with_is_kept_only_while_someone_looks() {
    let mut w = Work::new();
    let (id, _) = w.inspect("boxes.woff");
    let file = w.file(id, 0).unwrap();
    assert_eq!(file[..4], [0, 1, 0, 0], "unpacked");
    w.ide.release_artifact_picture(id);
    let entry = w.ide.artifact(id).unwrap();
    assert!(entry.font(0).is_none() && entry.inspection().is_some());
    assert_eq!(Arc::strong_count(&file), 1, "nobody else keeps it");

    // One font of a collection at a time.
    let (id, found) = w.inspect("both.ttc");
    assert_eq!(found.unwrap().fonts.len(), 2);
    let second = w.file(id, 1).unwrap();
    assert!(w.ide.artifact(id).unwrap().font(0).is_none());
    assert_ne!(second, w.file(id, 0).unwrap());
    assert!(w.ide.open_artifact_font(id, 2).is_err());
}

#[test]
fn what_cannot_be_drawn_is_said() {
    let mut w = Work::new();
    // WOFF2 opens and says why there is no more.
    let (id, found) = w.inspect("boxes.woff2");
    assert!(found.unwrap().warnings[0].contains("Brotli"));
    assert!(w.ide.open_artifact_font(id, 0).is_err());
    let (_, found) = w.inspect("text.ttf");
    assert!(found.unwrap_err().contains("no installed inspector"));
    // A file that changed since is not drawn as the old one.
    let (id, _) = w.inspect("boxes.ttf");
    fs::copy(w.root.join("both.ttc"), w.root.join("boxes.ttf")).unwrap();
    assert!(w.file(id, 0).unwrap_err().contains("changed"));
}
