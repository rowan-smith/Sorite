//! What the Generated Code window shows of files that generators wrote
//! (P4E-057).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use ide_core::config::ConfigPaths;
use ide_core::generated_code::{EXTENSION, Found};
use ide_core::{Ide, IdeOptions, ProjectsState};
use ide_workbench::model::generated_code::{self as model, GeneratedCodeModel, Row};

/// Twenty mappers, and a file of a build script whose source changed after.
fn find(dir: &Path) -> (Arc<Found>, PathBuf) {
    let root = ide_core::workspace::canonicalize(dir).unwrap().join("shop");
    let real = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/code-quality/generated-code/tests/real");
    let real = |name: &str| std::fs::read_to_string(real.join(name)).unwrap();
    let write = |path: &str, text: &str| {
        let path = path.split('/').fold(root.clone(), |p, n| p.join(n));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    };
    let manifest = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    write("Cargo.toml", manifest);
    write("src/main.rs", "fn main() {}\n");
    write("build.rs", "fn main() {}\n");
    write("prices.txt", "3\n");
    let run = "target/debug/build/shop-be0ba3abcb2774bf";
    let output = write(&format!("{run}/output"), &real("build-script.txt"));
    write(
        &format!("{run}/out/prices.rs"),
        "pub const PRICES: &[u32] = &[3];\n",
    );
    let before = SystemTime::now() - Duration::from_secs(600);
    let output = std::fs::File::options().write(true).open(output).unwrap();
    output.set_modified(before).unwrap();
    write(
        "java/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>s</groupId><artifactId>s</artifactId><version>1</version></project>",
    );
    write("java/src/main/java/shop/Item.java", "package shop;\n");
    for i in 0..20 {
        let name = format!("java/target/generated-sources/annotations/shop/Mapper{i:02}Impl.java");
        write(&name, &real("ItemMapperImpl.java"));
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.request_projects().unwrap();
    let wait = |ide: &mut Ide, done: fn(&Ide) -> bool| {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(ide) {
            assert!(Instant::now() < end);
            ide.wait_for_background(Duration::from_millis(5));
            ide.poll(Instant::now());
        }
    };
    wait(&mut ide, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    ide.look_for_generated().unwrap();
    wait(&mut ide, |ide| !ide.looking_for_generated());
    (Arc::clone(ide.generated_files().unwrap().0), root)
}

fn said(rows: &[Row]) -> Vec<String> {
    rows.iter().map(Row::said).collect()
}

#[test]
fn files_stand_under_their_generator_and_say_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (found, _) = find(dir.path());
    assert_eq!(model::summary(&found), "21 files, 1 out of date.");
    let mut m = GeneratedCodeModel::default();
    m.view(&found, 1);
    // A generator of many files is closed.
    assert_eq!(
        said(m.rows()),
        [
            "Build script of shop, 1 file, 1 out of date",
            "prices.rs, prices.txt changed, from prices.txt and 1 more",
            "MappingProcessor, 20 files",
        ]
    );
    assert!(m.rows()[1].out_of_date && m.chosen_file().is_none());
    m.step(1);
    m.step(1);
    let file = &found.files[m.chosen_file().unwrap()];
    let details = model::details(file, SystemTime::now());
    let of = |name: &str| &details.iter().find(|(n, _)| *n == name).unwrap().1;
    assert_eq!(
        of("File"),
        "target/debug/build/shop-be0ba3abcb2774bf/out/prices.rs"
    );
    assert_eq!(of("State"), "Out of date: prices.txt changed. Build again.");
    m.up();
    assert!(m.is_chosen(&m.rows()[0]));

    // It opens, and a filter opens what it finds.
    m.toggle(&m.rows()[2].clone());
    m.view(&found, 1);
    assert_eq!(m.rows().len(), 23);
    m.toggle(&m.rows()[2].clone());
    m.filter = "mapper07".into();
    m.view(&found, 1);
    assert_eq!(
        said(m.rows()),
        ["MappingProcessor, 1 file"],
        "closed by hand"
    );
    m.toggle(&m.rows()[0].clone());
    m.view(&found, 1);
    assert_eq!(m.rows()[1].text, "Mapper07Impl.java");
    m.choose(&m.rows()[1].clone());
    let file = &found.files[m.chosen_file().unwrap()];
    let details = model::details(file, SystemTime::now());
    assert!(
        details
            .iter()
            .any(|(n, v)| *n == "Written by" && v == "org.mapstruct.ap.MappingProcessor 1.6.3")
    );
    assert!(details.iter().any(|(_, v)| v.starts_with("Not known. ")));
}

#[test]
fn nothing_found_says_what_to_do() {
    let text = model::summary(&Found::default());
    assert!(
        text.contains("Build the project, then look again"),
        "{text}"
    );
}
