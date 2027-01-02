//! P4E-057: generated files are found in the build folders when somebody
//! asks, with who wrote them, from what, and whether that changed since.
//! They are not edited, and a line leads to where it came from and back.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ide_core::artifacts::DocumentView;
use ide_core::config::ConfigPaths;
use ide_core::generated_code::{EXTENSION, File, SHOW, State, VIEW};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions, ProjectsState};

fn real(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = dir.join("../../extensions/code-quality/generated-code/tests/real");
    fs::read_to_string(dir.join(name)).unwrap()
}

struct Fixture {
    ide: Ide,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

const RAZOR: &str = "web/obj/Debug/net10.0/generated/Microsoft.CodeAnalysis.Razor.Compiler/\
                     Microsoft.NET.Sdk.Razor.SourceGenerators.RazorSourceGenerator/Pages/\
                     Index_cshtml.g.cs";
const SCRIPT: &str = "target/debug/build/shop-be0ba3abcb2774bf";
const MAPPER: &str = "java/target/generated-sources/annotations/shop/ItemMapperImpl.java";

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("shop");
        fs::create_dir_all(&root).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        let f = |path: &str, text: &str| write(&root, path, text);
        f(
            "Cargo.toml",
            "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        f("src/main.rs", "fn main() {}\n");
        f("build.rs", "fn main() {}\n");
        f("prices.txt", "3\n5\n");
        // What the script printed, and its files: this run and one before.
        let old = "target/debug/build/shop-aaaaaaaaaaaaaaaa";
        for (folder, age) in [(old, 500), (SCRIPT, 100)] {
            f(&format!("{folder}/output"), &real("build-script.txt"));
            let text = "pub const PRICES: &[u32] = &[3, 5];\n";
            f(&format!("{folder}/out/prices.rs"), text);
            for name in ["output", "out/prices.rs"] {
                aged(&root.join(folder).join(name), age);
            }
        }
        f("target/debug/deps/not_this.rs", "// generated\n");
        f(
            "web/Web.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup>\
             <TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>",
        );
        f("web/Pages/Index.cshtml", &real("Index.cshtml"));
        let page = root.join("web/Pages/Index.cshtml");
        let text = real("Index_cshtml.g.cs").replace(
            "/tmp/gen/net/Pages/Index.cshtml",
            &page.display().to_string(),
        );
        f(RAZOR, &text);
        f(
            "java/pom.xml",
            "<project><modelVersion>4.0.0</modelVersion><groupId>s</groupId><artifactId>s</artifactId><version>1</version></project>",
        );
        f("java/src/main/java/shop/Item.java", "package shop;\n");
        f(MAPPER, &real("ItemMapperImpl.java"));
        for name in ["prices.txt", "build.rs", "web/Pages/Index.cshtml"] {
            aged(&root.join(name), 1000);
        }
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        ide.request_projects().unwrap();
        let mut f = Self {
            ide,
            root,
            _dir: dir,
        };
        f.until("projects", |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        f
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.ide.poll(Instant::now());
            if done(&mut self.ide) {
                return;
            }
            assert!(Instant::now() < end, "no {what}");
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn look(&mut self) -> Vec<File> {
        self.ide.look_for_generated().unwrap();
        self.until("files", |ide| !ide.looking_for_generated());
        self.ide.generated_files().unwrap().0.files.clone()
    }

    fn at(&self, name: &str) -> PathBuf {
        name.split('/').fold(self.root.clone(), |p, n| p.join(n))
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let path = path.split('/').fold(root.to_path_buf(), |p, n| p.join(n));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn aged(path: &Path, seconds: u64) {
    let at = SystemTime::now() - Duration::from_secs(seconds);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
}

fn file<'a>(all: &'a [File], path: &Path) -> &'a File {
    let names: Vec<_> = all.iter().map(|f| &f.path).collect();
    (all.iter().find(|f| f.path == path))
        .unwrap_or_else(|| panic!("no {} in {names:?}", path.display()))
}

#[test]
fn files_are_found_with_who_wrote_them_and_from_what() {
    let mut f = Fixture::new();
    assert!(f.ide.generated_files().is_none(), "nobody asked");
    let all = f.look();
    assert_eq!(all.len(), 3, "{all:#?}");
    assert_eq!(f.ide.generated_files().unwrap().0.older, 1);

    let script = file(&all, &f.at(&format!("{SCRIPT}/out/prices.rs")));
    assert_eq!(script.generator, "Build script of shop");
    let inputs: Vec<_> = script.inputs.iter().map(|(n, p)| (n, p.clone())).collect();
    assert_eq!(inputs[0], (&"prices.txt".into(), Some(f.at("prices.txt"))));
    assert_eq!(script.state, State::Current);

    let page = f.at("web/Pages/Index.cshtml");
    let razor = file(&all, &f.at(RAZOR));
    assert_eq!(razor.generator, "RazorSourceGenerator");
    assert_eq!(razor.state, State::Current, "by its checksum");
    assert_eq!(razor.inputs[0].1, Some(page.clone()));

    let mapper = file(&all, &f.at(MAPPER));
    assert_eq!(mapper.generator, "MappingProcessor");
    assert_eq!(mapper.version.as_deref(), Some("1.6.3"));
    assert!(matches!(mapper.state, State::Unknown(_)), "it says nothing");

    // Both sources change: one is known by its time, one by its content.
    fs::write(f.at("prices.txt"), "4\n").unwrap();
    fs::write(&page, "@page\n<h1>Sum</h1>\n").unwrap();
    aged(&page, 1000);
    let all = f.look();
    let of = |path: PathBuf| file(&all, &path).state.clone();
    let prices = State::OutOfDate(f.at("prices.txt"));
    assert_eq!(of(f.at(&format!("{SCRIPT}/out/prices.rs"))), prices);
    assert_eq!(of(f.at(RAZOR)), State::OutOfDate(page));
}

#[test]
fn a_line_leads_to_where_it_came_from_and_back() {
    let mut f = Fixture::new();
    f.look();
    let page = f.at("web/Pages/Index.cshtml");
    let made = f.ide.open_file(&f.at(RAZOR)).unwrap();
    let text = f.ide.document(made).unwrap().text.text();
    let line = |what: &str| text.lines().position(|l| l.contains(what)).unwrap() as u32 + 1;
    let written = line("Write(1 + 2");
    let origin = f.ide.generated_origin(made, written);
    assert_eq!(origin, Ok((page.clone(), 3)));
    assert_eq!(
        f.ide.generated_from(&page, 3),
        [(f.at(RAZOR), written)],
        "and back"
    );
    assert!(f.ide.generated_from(&page, 2).is_empty());
    let own = f.ide.generated_origin(made, line("public async"));
    assert_eq!(
        own.unwrap_err(),
        "This line was written by the generator itself."
    );
    let plain = f.ide.open_file(&f.at("src/main.rs")).unwrap();
    let why = f.ide.generated_origin(plain, 1).unwrap_err();
    assert!(why.contains("does not record"), "{why}");
}

#[test]
fn a_listed_file_is_not_edited_and_nothing_is_left_when_it_goes_off() {
    let mut f = Fixture::new();
    f.look();
    let path = f.at(&format!("{SCRIPT}/out/prices.rs"));
    let id = f.ide.open_file(&path).unwrap();
    assert!(f.ide.is_read_only(id));
    let before = f.ide.document(id).unwrap().text.text();
    f.ide.edit(id, EditCommand::Type("x".into()));
    assert_eq!(f.ide.document(id).unwrap().text.text(), before);

    let there = |ide: &Ide| ide.commands().iter().any(|c| c.id == SHOW);
    assert!(there(&f.ide));
    f.ide.look_for_generated().unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!f.ide.looking_for_generated());
    f.ide.wait_for_background(Duration::from_millis(50));
    f.ide.poll(Instant::now());
    assert!(f.ide.generated_files().is_none());
    assert!(!there(&f.ide));
    assert!(!f.ide.presentation().views().iter().any(|v| v.id == VIEW));
    assert!(!f.ide.is_read_only(id), "as it was");
    assert!(f.ide.look_for_generated().is_err());
}

#[test]
fn the_preprocessor_runs_only_with_permission() {
    let mut f = Fixture::new();
    write(&f.root, "c/area.h", "#define AREA(w, h) ((w) * (h))\n");
    let main = "#include \"area.h\"\nint a = AREA(2, 3);\n";
    write(&f.root, "c/main.c", main);
    let path = f.at("c/main.c");
    let why = f.ide.show_preprocessed(&path).unwrap_err();
    assert!(why.contains("may not do yet"), "{why}");
    f.ide.set_workspace_trust(true).unwrap();
    let id = match f.ide.show_preprocessed(&path) {
        Ok(id) => id,
        Err(why) => {
            assert!(why.contains("no tool for this listing"), "{why}");
            eprintln!("skipped: no C compiler here");
            return;
        }
    };
    f.until("text", |ide| !ide.artifact(id).unwrap().busy());
    let entry = f.ide.artifact(id).unwrap();
    let Some(DocumentView::Ready(text)) = entry.document("listing") else {
        panic!("{:?}", entry.view);
    };
    assert_eq!(text.text, "int a = ((2) * (3));\n");
    let back = f.ide.artifact_target(id, "listing", 1);
    let want = ide_core::artifacts::ArtifactTarget::Source { path, line: 2 };
    assert_eq!(back, Ok(want));
}
