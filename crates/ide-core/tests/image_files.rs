//! Image Inspector (P4E-037): which files open as a picture, the pixels
//! that are kept only while someone looks, comparing two, and nothing left
//! when it is off.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::artifacts::{ArtifactId, DifferenceView, Inspection, Picture, PictureView};
use ide_core::config::ConfigPaths;
use ide_core::image_files::{EXTENSION, INSPECT};
use ide_core::{Ide, IdeOptions};

const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="#ff0000" d="M0 0h8v16H0z"/></svg>"##;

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
        fs::create_dir_all(base.join("config")).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/productivity/image-inspector/tests/fixtures");
        for name in [
            "badge.png",
            "badge-small.png",
            "texts.png",
            "photo.jpg",
            "sizes.ico",
        ] {
            fs::copy(from.join(name), root.join(name)).unwrap();
        }
        fs::write(root.join("icon.svg"), ICON).unwrap();
        fs::write(root.join("bad.svg"), "<svg><script>x()</script></svg>").unwrap();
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
        let end = Instant::now() + Duration::from_secs(30);
        while !ready(&self.ide) {
            assert!(Instant::now() < end, "{what} did not come");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn inspect(&mut self, name: &str) -> (ArtifactId, Arc<Inspection>) {
        let id = self.ide.inspect_artifact(&self.root.join(name)).unwrap();
        self.until(name, |ide| !ide.artifact(id).unwrap().busy());
        let entry = self.ide.artifact(id).unwrap();
        let found = entry
            .inspection()
            .unwrap_or_else(|| panic!("{:?}", entry.view));
        (id, Arc::clone(found))
    }

    fn draw(&mut self, id: ArtifactId, index: usize, side: u32) -> Result<Arc<Picture>, String> {
        self.ide.open_artifact_picture(id, index, side)?;
        self.until("the picture", |ide| {
            let view = ide.artifact(id).unwrap().picture(index);
            view.is_some_and(|v| *v != PictureView::Loading)
        });
        match self.ide.artifact(id).unwrap().picture(index).unwrap() {
            PictureView::Ready(picture) => Ok(Arc::clone(picture)),
            PictureView::Failed(why) => Err(why.clone()),
            PictureView::Loading => unreachable!(),
        }
    }
}

#[test]
fn an_image_opens_as_a_picture_while_the_extension_is_on() {
    let mut w = Work::new();
    let at = |name: &str| w.root.join(name);
    for (name, opens) in [
        ("badge.png", true),
        ("PHOTO.JPG", true),
        ("sizes.ico", true),
        // Text, which has its own command.
        ("icon.svg", false),
        ("notes.txt", false),
        ("png", false),
    ] {
        assert_eq!(w.ide.opens_as_picture(&at(name)), opens, "{name}");
    }
    assert!(!w.ide.opens_as_picture(Path::new("/elsewhere/badge.png")));
    assert!(w.ide.commands().get(INSPECT).is_some());

    let (id, found) = w.inspect("badge.png");
    assert_eq!(found.kind, "PNG image");
    assert_eq!(found.pictures.len(), 1);
    let provider = w.ide.artifact(id).unwrap().provider.clone().unwrap();
    assert_eq!(provider.0, "sorite.image-inspector/images");
    w.draw(id, 0, 4096).unwrap();

    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!w.ide.opens_as_picture(&w.root.join("badge.png")));
    assert!(w.ide.commands().get(INSPECT).is_none());
    let entry = w.ide.artifact(id).unwrap();
    assert!(entry.inspection().is_none() && entry.picture(0).is_none());
    assert!(w.ide.open_artifact_picture(id, 0, 4096).is_err());
    let left = w.ide.artifact_providers();
    assert!(
        left.iter().all(|(p, _)| !p.starts_with(EXTENSION)),
        "{left:?}"
    );
}

#[test]
fn pixels_are_kept_only_while_someone_looks() {
    let mut w = Work::new();
    let (id, _) = w.inspect("badge.png");
    let whole = w.draw(id, 0, 4096).unwrap();
    assert_eq!((whole.width, whole.height, whole.reduced), (256, 256, 1));
    // Asked again, it is the same drawing.
    let calls = w.ide.artifact_provider_calls();
    assert!(Arc::ptr_eq(&whole, &w.draw(id, 0, 4096).unwrap()));
    assert_eq!(w.ide.artifact_provider_calls(), calls);

    let pixels = Arc::downgrade(&whole);
    drop(whole);
    w.ide.release_artifact_picture(id);
    assert!(pixels.upgrade().is_none(), "the pixels are freed");
    assert!(w.ide.artifact(id).unwrap().inspection().is_some());

    let small = w.draw(id, 0, 100).unwrap();
    assert_eq!((small.width, small.reduced), (86, 3));
    // Released while it is drawn: nothing comes after all.
    w.ide.release_artifact_picture(id);
    w.ide.open_artifact_picture(id, 0, 4096).unwrap();
    w.ide.release_artifact_picture(id);
    let (_, _) = w.inspect("texts.png");
    assert!(w.ide.artifact(id).unwrap().picture(0).is_none());
}

#[test]
fn another_size_of_an_icon_takes_the_place_of_the_first() {
    let mut w = Work::new();
    let (id, found) = w.inspect("sizes.ico");
    assert_eq!(found.pictures.len(), 3);
    assert_eq!(w.draw(id, 0, 4096).unwrap().width, 16);
    assert_eq!(w.draw(id, 2, 4096).unwrap().width, 48);
    assert!(w.ide.artifact(id).unwrap().picture(0).is_none());
    assert!(w.ide.open_artifact_picture(id, 3, 4096).is_err());
}

#[test]
fn a_changed_file_shows_no_pixels_of_another() {
    let mut w = Work::new();
    let (id, _) = w.inspect("badge.png");
    fs::copy(w.root.join("texts.png"), w.root.join("badge.png")).unwrap();
    let why = w.draw(id, 0, 4096).unwrap_err();
    assert!(why.contains("changed"), "{why}");
    assert!(w.ide.artifact(id).unwrap().stale);
}

#[test]
fn two_pictures_are_compared_pixel_by_pixel() {
    let mut w = Work::new();
    let (old, _) = w.inspect("badge.png");
    let (new, _) = w.inspect("badge-small.png");
    assert!(
        w.ide.compare_artifact_pictures(old, new).is_err(),
        "not drawn yet"
    );
    let (a, b) = (w.draw(old, 0, 4096).unwrap(), w.draw(new, 0, 4096).unwrap());
    let compare = |w: &mut Work, old, new| {
        w.ide.compare_artifact_pictures(old, new).unwrap();
        w.until("the difference", |ide| {
            let view = ide.artifact(new).unwrap().difference(old);
            view.is_some_and(|v| *v != DifferenceView::Working)
        });
        w.ide
            .artifact(new)
            .unwrap()
            .difference(old)
            .unwrap()
            .clone()
    };
    let DifferenceView::Ready(Some(found)) = compare(&mut w, old, new) else {
        panic!("they have one size");
    };
    let pairs = a.rgba.chunks(4).zip(b.rgba.chunks(4));
    let differ: Vec<bool> = pairs
        .map(|(a, b)| a != b && (a[3], b[3]) != (0, 0))
        .collect();
    assert_eq!(found.pixels, 256 * 256);
    assert_eq!(
        found.different,
        differ.iter().filter(|d| **d).count() as u64
    );
    assert!(found.different > 0 && found.largest > 0);
    let marked = found.mask.rgba.chunks(4).map(|p| p[3] == 255);
    assert!(marked.eq(differ), "marked where they differ");

    let (other, _) = w.inspect("texts.png");
    w.draw(other, 0, 4096).unwrap();
    assert_eq!(compare(&mut w, old, other), DifferenceView::Ready(None));
    w.ide.release_artifact_picture(other);
    assert!(w.ide.artifact(other).unwrap().difference(old).is_none());
}

#[test]
fn an_svg_file_is_checked_before_it_is_drawn() {
    let mut w = Work::new();
    let (id, found) = w.inspect("icon.svg");
    assert_eq!(found.kind, "SVG image");
    assert!(
        found
            .summary
            .contains(&("View box".into(), "0 0 16 16".into()))
    );
    assert!(
        found
            .summary
            .contains(&("Colours".into(), "#ff0000".into()))
    );
    let picture = w.draw(id, 0, 4096).unwrap();
    let (x, y) = (picture.width / 4, picture.height / 2);
    assert_eq!(picture.pixel(x, y), Some([255, 0, 0, 255]));
    assert_eq!(picture.pixel(3 * x, y).unwrap()[3], 0);
    assert_eq!(
        picture.transparent,
        u64::from(picture.width * picture.height / 2)
    );

    let (id, found) = w.inspect("bad.svg");
    let why = found.pictures[0].undrawn.clone().unwrap();
    assert!(why.contains("Sorite does not draw this file"), "{why}");
    assert_eq!(w.draw(id, 0, 4096), Err(why));
}

#[test]
fn opening_a_picture_raises_no_notification() {
    let mut w = Work::new();
    let count = w.ide.notifications_since(0).live.len();
    w.inspect("badge.png");
    assert_eq!(w.ide.notifications_since(0).live.len(), count);
}

/// Run by hand: `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement; needs SORITE_LARGE, a large PNG file"]
fn how_long_a_large_picture_takes() {
    let mut w = Work::new();
    fs::copy(
        std::env::var("SORITE_LARGE").unwrap(),
        w.root.join("large.png"),
    )
    .unwrap();
    let start = Instant::now();
    let (id, found) = w.inspect("large.png");
    eprintln!("read: {:?} {:?}", start.elapsed(), found.summary[0]);
    let start = Instant::now();
    let picture = w.draw(id, 0, 8192).unwrap();
    eprintln!("drawn: {:?} at 1/{}", start.elapsed(), picture.reduced);
}
