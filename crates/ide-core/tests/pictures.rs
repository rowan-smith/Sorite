//! The SVG files and elements that a text names or writes (P4E-032): which
//! file a path means, what is read, and when it is looked at again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::decorations::{ComputedKind, PictureSource};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::icon_images::Raster;
use ide_core::pictures::{Picture, PictureFacts};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const ICONS: &str = "sorite.icon-preview";
const RED: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 4\"><path fill=\"#f00\" d=\"M0 0h4v4H0z\"/></svg>";
const BLUE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><path fill=\"#00f\" d=\"M0 0h8v8H0z\"/></svg>";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in files {
        write(&root.join(path), text);
    }
    let options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(ICONS, true).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

type Place = (std::ops::Range<usize>, PictureSource);

fn places(ide: &Ide, doc: DocumentId) -> Vec<Place> {
    ide.decorations(doc, 0..1000)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Picture { source, .. }) => {
                Some((d.range, source))
            }
            _ => None,
        })
        .collect()
}

fn until<T>(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if let Some(found) = done(ide) {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What every picture of `doc` comes to, once nothing is pending.
fn shown(ide: &mut Ide, doc: DocumentId) -> Vec<Option<Arc<Raster>>> {
    until(ide, "the pictures", |ide| {
        ide.begin_pictures();
        let found = places(ide, doc);
        found
            .into_iter()
            .map(
                |(range, source)| match ide.picture(doc, range, source, 16) {
                    Picture::Pending => None,
                    Picture::Nothing | Picture::Refused => Some(None),
                    Picture::Ready(raster) => Some(Some(raster)),
                },
            )
            .collect()
    })
}

fn facts(ide: &Ide, doc: DocumentId) -> Vec<Option<PictureFacts>> {
    places(ide, doc)
        .into_iter()
        .map(|(range, source)| ide.picture_facts(doc, range, source))
        .collect()
}

/// The colour in the middle.
fn middle(raster: &Option<Arc<Raster>>) -> Option<[u8; 4]> {
    let r = raster.as_ref()?;
    let at = ((r.side / 2) * r.side + r.side / 2) as usize * 4;
    Some(r.rgba[at..at + 4].try_into().unwrap())
}

const R: Option<[u8; 4]> = Some([255, 0, 0, 255]);
const B: Option<[u8; 4]> = Some([0, 0, 255, 255]);

#[test]
fn a_path_means_the_file_that_the_project_would_use() {
    let mut f = fixture(&[
        (
            "web/src/app.tsx",
            "import A from \"./a.svg\";\nimport B from \"../b.svg?react\";\nimport C from \"icons/c.svg\";\nconst d = \"/d.svg\";\nconst e = \"assets/e.svg\";\nconst f = \"./none.svg\";\n",
        ),
        ("web/src/a.svg", RED),
        ("web/b.svg", BLUE),
        ("web/node_modules/icons/c.svg", RED),
        ("web/public/d.svg", BLUE),
        ("assets/e.svg", RED),
    ]);
    let doc = f.ide.open_file(&f.root.join("web/src/app.tsx")).unwrap();
    let all = shown(&mut f.ide, doc);
    let colours: Vec<_> = all.iter().map(middle).collect();
    assert_eq!(colours, [R, B, R, B, R, None]);
    let about = facts(&f.ide, doc);
    let first = about[0].as_ref().unwrap();
    assert_eq!(first.path, Some(f.root.join("web/src/a.svg")));
    assert_eq!(first.about.as_ref().unwrap().view, "0 0 4 4");
    assert_eq!(first.about.as_ref().unwrap().colours, ["#f00"]);
    assert_eq!(about[5], None);
}

/// Outside the folder nothing is read, through `..` or a link, and what the
/// checks refuse is said and not drawn.
#[test]
fn nothing_outside_is_read_and_a_refusal_is_said() {
    let mut f = fixture(&[
        (
            "a.html",
            "<img src=\"../secret.svg\">\n<img src=\"linked.svg\">\n<img src=\"script.svg\">\n<img src=\"far.svg\">\n<img src=\"folder.svg\">\n",
        ),
        (
            "script.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 4\"><script>alert(1)</script></svg>",
        ),
        (
            "far.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 4\"><image href=\"https://example.com/a.png\"/></svg>",
        ),
        ("folder.svg/x", ""),
        ("../secret.svg", RED),
    ]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(f.root.join("../secret.svg"), f.root.join("linked.svg")).unwrap();
    let doc = f.ide.open_file(&f.root.join("a.html")).unwrap();
    assert!(shown(&mut f.ide, doc).iter().all(Option::is_none));
    let about = facts(&f.ide, doc);
    assert_eq!((&about[0], &about[1], &about[4]), (&None, &None, &None));
    let why = |i: usize| about[i].clone().unwrap().about.unwrap_err();
    assert!(why(2).contains("script"), "{}", why(2));
    assert!(why(3).contains("image"), "{}", why(3));
}

#[test]
fn an_element_is_drawn_as_it_is_written_and_follows_the_text() {
    let mut f = fixture(&[
        (
            "icon.tsx",
            "export const Icon = (props) => (\n  <svg viewBox=\"0 0 4 4\" className=\"icon\" strokeWidth={0} {...props}>\n    <path fill=\"#f00\" d=\"M0 0h4v4H0z\" />\n  </svg>\n);\n",
        ),
        (
            "later.html",
            "<svg viewBox='0 0 4 4'><path d=\"{{ path }}\" fill=red /><text>a</text></svg>",
        ),
    ]);
    let doc = f.ide.open_file(&f.root.join("icon.tsx")).unwrap();
    assert_eq!(middle(&shown(&mut f.ide, doc)[0]), R);
    let text = f.ide.document(doc).unwrap().text.text();
    let at = text.find("#f00").unwrap();
    f.ide.set_selection(
        doc,
        Selection {
            anchor: at,
            head: at + 4,
        },
    );
    f.ide.edit(doc, EditCommand::Insert("#00f".into()));
    assert_eq!(middle(&shown(&mut f.ide, doc)[0]), B);

    let other = f.ide.open_file(&f.root.join("later.html")).unwrap();
    assert_eq!(shown(&mut f.ide, other), [None]);
    let about = facts(&f.ide, other)[0].clone().unwrap();
    assert!(about.path.is_none() && about.about.is_err());
}

/// A file that changes, appears or goes is seen without asking again.
#[test]
fn a_change_on_disk_is_followed() {
    let mut f = fixture(&[
        (
            "a.css",
            "i { background: url(a.svg) }\nb { background: url(b.svg) }\n",
        ),
        ("a.svg", RED),
    ]);
    let doc = f.ide.open_file(&f.root.join("a.css")).unwrap();
    let colours = |ide: &mut Ide| -> Vec<_> { shown(ide, doc).iter().map(middle).collect() };
    assert_eq!(colours(&mut f.ide), [R, None]);
    f.ide.poll(Instant::now());
    write(&f.root.join("a.svg"), BLUE);
    write(&f.root.join("b.svg"), RED);
    until(&mut f.ide, "the change", |ide| {
        (colours(ide) == [B, R]).then_some(())
    });
    fs::remove_file(f.root.join("a.svg")).unwrap();
    until(&mut f.ide, "the file gone", |ide| {
        (colours(ide) == [None, R]).then_some(())
    });
}

/// Off, nothing is found, read, watched or kept.
#[test]
fn off_is_dead() {
    let mut f = fixture(&[
        ("a.css", "i { background: url(x/a.svg) }\n"),
        ("x/a.svg", RED),
    ]);
    let doc = f.ide.open_file(&f.root.join("a.css")).unwrap();
    assert_eq!(middle(&shown(&mut f.ide, doc)[0]), R);
    assert!(f.ide.icon_images().stats().images > 0);
    let place = places(&f.ide, doc)[0].clone();
    f.ide.set_extension_enabled(ICONS, false).unwrap();
    f.ide.poll(Instant::now());
    assert!(places(&f.ide, doc).is_empty());
    assert!(f.ide.picture_facts(doc, place.0, place.1).is_none());
}

/// Time of the editor's questions per frame, off and on.
#[test]
#[ignore = "measures; run it alone in an optimised build"]
fn what_icon_preview_costs() {
    for count in [40usize, 1000] {
        let mut files = Vec::new();
        let mut page = String::new();
        for i in 0..count {
            let icon = RED.replace("0 0 4 4", &format!("0 0 4 {}", 4 + i));
            files.push((format!("icons/i{i}.svg"), icon));
            page += &format!("<img src=\"icons/i{i}.svg\" alt=\"{i}\">\n");
        }
        files.push(("page.html".into(), page));
        let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (&**a, &**b)).collect();
        let mut f = fixture(&files);
        f.ide.set_extension_enabled(ICONS, false).unwrap();
        let doc = f.ide.open_file(&f.root.join("page.html")).unwrap();
        let frame = |ide: &mut Ide, first: usize| {
            ide.begin_pictures();
            let mut ready = 0;
            for d in ide.decorations(doc, first..first + 40) {
                if let DecorationKind::Computed(ComputedKind::Picture { source, .. }) = d.kind {
                    let drawn = ide.picture(doc, d.range, source, 32);
                    ready += usize::from(matches!(drawn, Picture::Ready(_)));
                }
            }
            ready
        };
        let each = |ide: &mut Ide| {
            let t = Instant::now();
            for _ in 0..500 {
                std::hint::black_box(frame(ide, 0));
            }
            t.elapsed() / 500
        };
        let off = each(&mut f.ide);
        f.ide.set_extension_enabled(ICONS, true).unwrap();
        let t = Instant::now();
        until(&mut f.ide, "the icons", |ide| {
            (frame(ide, 0) == 40).then_some(())
        });
        let first = t.elapsed();
        let on = each(&mut f.ide);
        let t = Instant::now();
        let mut slowest = Duration::ZERO;
        let last = (count - 40) / 40;
        for page in 0..=last {
            let turn = Instant::now();
            f.ide.poll(Instant::now());
            frame(&mut f.ide, page * 40);
            slowest = slowest.max(turn.elapsed());
        }
        let through = t.elapsed();
        println!(
            "COST {count} icons: off {off:?}, first {first:?}, a frame {on:?}, all pages {through:?}, slowest {slowest:?}"
        );
    }
}
