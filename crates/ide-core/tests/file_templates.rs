//! Project and File Templates (P4E-039): what a folder suggests, the change
//! that is shown before it is made, undoing it, and the person's own
//! templates.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::file_templates::{EXTENSION, FROM_FILE, IMPORT, NEW, OWN_LIST};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use ide_languages::blueprints::Answers;

struct Work {
    dir: tempfile::TempDir,
    ide: Ide,
    root: PathBuf,
}

const SHOP: &[(&str, &str)] = &[
    ("src/Shop/Shop.csproj", "<Project/>"),
    ("src/Shop/Orders/Order.cs", "namespace Shop.Orders;\n"),
    ("tests/Shop.Tests.csproj", "Include=\"NUnit\""),
    ("tools/setup.py", ""),
];

impl Work {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("work");
        fs::create_dir_all(base.join("config")).unwrap();
        fs::create_dir_all(&root).unwrap();
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self { dir, ide, root }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(&self.ide) {
            assert!(Instant::now() < end, "{what} never came");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn id(&self, short: &str) -> String {
        let all = self.ide.file_blueprints(&self.root);
        let found = all.iter().find(|(b, _)| b.blueprint.id == short);
        found.unwrap_or_else(|| panic!("no {short}")).0.id.clone()
    }

    /// The answers that the template begins with in `folder`, and `name`.
    fn answers(&self, id: &str, folder: &Path, name: &str) -> (Answers, Vec<String>) {
        let all = self.ide.file_blueprints(folder);
        let b = &all.iter().find(|(b, _)| b.id == id).unwrap().0.blueprint;
        let first = self.ide.first_answers(b, Some(folder));
        let mut answers = first.answers;
        answers.insert("name".into(), name.into());
        (answers, first.why.into_values().collect())
    }

    fn open(&self, path: &str) -> ide_core::documents::DocumentId {
        let path = self.root.join(path);
        let found = self.ide.editor_documents().find(|d| d.path == path);
        found.unwrap().id
    }

    /// Every file below the workspace.
    fn on_disk(&self) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.push(name.replace('\\', "/"));
                if path.is_dir() {
                    walk(&path, root, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &self.root, &mut out);
        out.sort();
        out
    }
}

#[test]
fn a_type_gets_the_namespace_of_its_folder_and_can_be_undone() {
    let mut w = Work::new(SHOP);
    let before = w.on_disk();
    let orders = w.root.join("src/Shop/Orders");
    let all = w.ide.file_blueprints(&orders);
    assert!(all[0].1 && all[0].0.blueprint.languages == ["csharp"]);
    assert!(!all.last().unwrap().1);

    let id = w.id("csharp-type");
    let (answers, why) = w.answers(&id, &orders, "Bill");
    assert_eq!(answers["namespace"], "Shop.Orders");
    assert_eq!(why, ["as in Order.cs"]);
    let draft = w.ide.draft_from_template(&id, &orders, &answers).unwrap();
    assert!(draft.is_free() && draft.folders.is_empty());
    assert_eq!(draft.files[0].label, "src/Shop/Orders/Bill.cs");
    assert!(draft.files[0].text.starts_with("namespace Shop.Orders;\n"));
    assert_eq!(w.on_disk(), before, "nothing is made by looking");

    let doc = w.ide.create_from_draft(&draft).unwrap().unwrap();
    let text = w.ide.document(doc).unwrap().text.text().to_string();
    assert_eq!(text, draft.files[0].text);
    assert!(w.ide.document(doc).unwrap().is_dirty());
    let change = w.ide.transactions().last().unwrap().id;
    w.ide.undo_transaction(change).unwrap();
    assert!(w.ide.document(doc).is_none());
    assert_eq!(w.on_disk(), before);

    // The same again is one file, however often it was shown.
    w.ide.create_from_draft(&draft).unwrap().unwrap();
    assert!(w.ide.create_from_draft(&draft).is_err());
    let again = w.ide.draft_from_template(&id, &orders, &answers).unwrap();
    assert!(!again.is_free() && again.files[0].taken);
}

#[test]
fn a_test_uses_the_framework_of_the_project_or_asks() {
    let w = Work::new(SHOP);
    let id = w.id("csharp-test");
    let (answers, why) = w.answers(&id, &w.root.join("tests"), "Order");
    assert_eq!(answers["framework"], "NUnit");
    assert!(
        why.contains(&"as Shop.Tests.csproj uses it".to_owned()),
        "{why:?}"
    );
    // No evidence: the template's own first choice, with no reason given.
    let (answers, why) = w.answers(&id, &w.root.join("tools"), "Order");
    assert_eq!((answers["framework"].as_str(), why.len()), ("xUnit", 0));
}

#[test]
fn an_unsaved_file_is_read_as_it_is_in_the_editor() {
    let mut w = Work::new(SHOP);
    let orders = w.root.join("src/Shop/Orders");
    let doc = w.ide.open_file(&orders.join("Order.cs")).unwrap();
    w.ide
        .edit(doc, EditCommand::Insert("namespace Other;\n".into()));
    let id = w.id("csharp-type");
    assert_eq!(w.answers(&id, &orders, "Bill").0["namespace"], "Other");
}

#[test]
fn folders_are_made_with_the_files_and_removed_again() {
    let mut w = Work::new(SHOP);
    let before = w.on_disk();
    let to = w.ide.template_folder(&w.root, " new/place ").unwrap();
    let id = w.id("python-package");
    let (answers, _) = w.answers(&id, &to, "Order");
    let draft = w.ide.draft_from_template(&id, &to, &answers).unwrap();
    assert_eq!(draft.folders, ["new", "new/place", "new/place/order"]);
    w.ide.create_from_draft(&draft).unwrap().unwrap();
    let ended = |ide: &Ide| ide.resource_transactions().iter().all(|r| !r.running);
    w.until("the change", ended);
    let change = w.ide.transactions().last().unwrap().id;
    // One step takes back the text and the folders.
    w.ide.undo_change(change).unwrap();
    w.until("the undo", ended);
    assert_eq!(w.on_disk(), before);
    // The text alone would be half the change.
    assert!(w.ide.undone_transactions().is_empty());

    let draft = w.ide.draft_from_template(&id, &to, &answers).unwrap();
    let doc = w.ide.create_from_draft(&draft).unwrap().unwrap();
    w.until("the change", ended);
    for doc in [doc, w.open("new/place/order/__init__.py")] {
        w.ide.save(doc).unwrap();
        w.until("the save", |ide| !ide.document(doc).unwrap().is_dirty());
    }
    let order = fs::read_to_string(to.join("order/core.py")).unwrap();
    assert_eq!(order, "\"\"\"core.\"\"\"\n");
    assert!(to.join("order/__init__.py").is_file());
}

#[test]
fn an_empty_file_is_made_at_once() {
    let mut w = Work::new(SHOP);
    let text = "format = 1\nname = \"Marker\"\n[[file]]\npath = \"a/b/.keep\"\n";
    w.ide.save_own_template(text).unwrap();
    let id = w.id("marker-template");
    let draft = w
        .ide
        .draft_from_template(&id, &w.root, &Answers::new())
        .unwrap();
    assert!(w.ide.create_from_draft(&draft).unwrap().is_none());
    let file = w.root.join("a/b/.keep");
    w.until("the file", |_| file.is_file());
}

#[test]
fn nothing_leaves_the_project_and_nothing_is_replaced() {
    let w = Work::new(SHOP);
    for bad in ["..", "/tmp", "a/../../b", "src/Shop/Shop.csproj"] {
        assert!(w.ide.template_folder(&w.root, bad).is_err(), "{bad}");
    }
    assert_eq!(w.ide.template_folder(&w.root, "").unwrap(), w.root);
    let id = w.id("csharp-type");
    let orders = w.root.join("src/Shop/Orders");
    let (answers, _) = w.answers(&id, &orders, "Order");
    let draft = w.ide.draft_from_template(&id, &orders, &answers).unwrap();
    assert!(draft.files[0].taken && !draft.is_free());
    let outside = w.dir.path().join("config");
    assert!(w.ide.draft_from_template(&id, &outside, &answers).is_err());
    let mut wrong = answers;
    wrong.insert("name".into(), "../x".into());
    assert!(w.ide.draft_from_template(&id, &orders, &wrong).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_project_is_not_followed() {
    let mut w = Work::new(SHOP);
    let away = w.dir.path().join("away");
    fs::create_dir(&away).unwrap();
    std::os::unix::fs::symlink(&away, w.root.join("link")).unwrap();
    assert!(w.ide.template_folder(&w.root, "link").is_err());
    assert!(w.ide.template_folder(&w.root, "link/new").is_err());
    // A name that is a link to nothing is taken too.
    std::os::unix::fs::symlink(away.join("none"), w.root.join("Bill.cs")).unwrap();
    let id = w.id("csharp-type");
    let (mut answers, _) = w.answers(&id, &w.root, "Bill");
    answers.insert("namespace".into(), "X".into());
    let draft = w.ide.draft_from_template(&id, &w.root, &answers).unwrap();
    assert!(draft.files[0].taken);
    // And one that turns up between the draft and the change.
    answers.insert("name".into(), "Later".into());
    let draft = w.ide.draft_from_template(&id, &w.root, &answers).unwrap();
    fs::write(w.root.join("Later.cs"), "theirs").unwrap();
    assert!(w.ide.create_from_draft(&draft).is_err());
    assert_eq!(
        fs::read_to_string(w.root.join("Later.cs")).unwrap(),
        "theirs"
    );
}

#[test]
fn ones_own_templates_are_files_that_others_can_read() {
    let mut w = Work::new(SHOP);
    let doc = w
        .ide
        .open_file(&w.root.join("src/Shop/Orders/Order.cs"))
        .unwrap();
    w.ide
        .edit(doc, EditCommand::Insert("class Order {}\n".into()));
    let text = w.ide.template_from_document(doc).unwrap();
    let first = w.ide.save_own_template(&text).unwrap();
    let second = w.ide.save_own_template(&text).unwrap();
    assert_eq!(first.file_name().unwrap(), "like-order-cs-template.toml");
    assert_eq!(second.file_name().unwrap(), "like-order-cs-template-2.toml");
    let id = w.id("like-order-cs-template");
    assert_eq!(id, "sorite.scaffolding/own#like-order-cs-template");
    let (answers, _) = w.answers(&id, &w.root, "Bill");
    let draft = w.ide.draft_from_template(&id, &w.root, &answers).unwrap();
    assert_eq!(draft.files[0].label, "Bill.cs");
    assert_eq!(
        draft.files[0].text,
        "class Bill {}\nnamespace Shop.Orders;\n"
    );

    // A file with a mistake says so and the others stay.
    let folder = w.ide.own_templates_folder();
    fs::write(folder.join("broken.toml"), "format = 1\nrun = \"rm\"\n").unwrap();
    w.ide.read_own_templates();
    let own = w.ide.own_templates();
    assert_eq!(own.len(), 3);
    assert!(own[0].read.as_ref().unwrap_err().contains("line 2"));
    w.id("like-order-cs-template");
    // Not a template: nothing is kept.
    assert!(w.ide.save_own_template("format = 1").is_err());
    // One of Sorite's to begin with.
    let text = w.ide.template_as_file(&w.id("csharp-type")).unwrap();
    let copy = w.ide.save_own_template(&text).unwrap();
    let (read, same) = w.ide.look_at_template(&copy).unwrap();
    assert_eq!((same, read.languages.len()), (text, 1));
}

#[test]
fn a_project_template_asks_and_its_answers_count() {
    let mut w = Work::new(SHOP);
    let all = w.ide.project_templates();
    let maven = all.iter().find(|t| t.id.ends_with("#java-maven")).unwrap();
    let b = w.ide.project_blueprint(&maven.id).unwrap();
    let mut answers = w.ide.first_answers(&b, None).answers;
    answers.insert("package".into(), "org.shop".into());
    answers.insert("java".into(), "17".into());
    let made = w
        .ide
        .create_project_with(&maven.id, "shop", w.dir.path(), &answers)
        .unwrap();
    let pom = fs::read_to_string(made.path.join("pom.xml")).unwrap();
    assert!(pom.contains(">17<"), "{pom}");
    assert!(made.path.join("src/main/java/org/shop/Main.java").is_file());
    answers.insert("java".into(), "one".into());
    let wrong = w
        .ide
        .create_project_with(&maven.id, "other", w.dir.path(), &answers);
    assert!(wrong.is_err() && !w.dir.path().join("other").exists());
}

#[test]
fn off_it_leaves_new_project_as_it_was() {
    let mut w = Work::new(SHOP);
    let has =
        |ide: &Ide| [NEW, FROM_FILE, IMPORT, OWN_LIST].map(|id| ide.commands().get(id).is_some());
    assert_eq!(has(&w.ide), [true; 4]);
    let with = w.ide.project_templates().len();
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(has(&w.ide), [false; 4]);
    assert!(w.ide.file_blueprints(&w.root).is_empty());
    let left = w.ide.project_templates();
    assert!(!left.is_empty() && left.len() < with);
    assert!(left.iter().all(|t| !t.id.starts_with(EXTENSION)));
    assert!(w.ide.save_own_template("").is_err());
    w.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert_eq!(w.ide.project_templates().len(), with);
    assert!(w.ide.project_template_refusals().is_empty());
}

#[test]
#[ignore = "a measurement: run it alone, with --nocapture"]
fn what_it_costs() {
    let mut w = Work::new(SHOP);
    let orders = w.root.join("src/Shop/Orders");
    for n in 0..5000 {
        let text = format!("namespace Shop.Orders;\n\npublic class Line{n};\n");
        fs::write(orders.join(format!("Line{n}.cs")), text).unwrap();
    }
    let id = w.id("csharp-service");
    let time = |what: &str, run: &mut dyn FnMut()| {
        let mut all: Vec<_> = (0..21)
            .map(|_| {
                let start = std::time::Instant::now();
                run();
                start.elapsed()
            })
            .collect();
        all.sort();
        println!("{what}: median {:?}, longest {:?}", all[10], all[20]);
    };
    time("list, 5,000 files in the folder", &mut || {
        assert!(!w.ide.file_blueprints(&orders).is_empty());
    });
    let mut answers = Answers::new();
    time("suggestions", &mut || {
        answers = w.answers(&id, &orders, "Order").0;
    });
    time("preview", &mut || {
        let draft = w.ide.draft_from_template(&id, &orders, &answers).unwrap();
        assert_eq!(draft.files.len(), 2);
    });
    time("switch on and off", &mut || {
        for on in [false, true] {
            w.ide
                .set_extension_enabled("sorite.scaffolding", on)
                .unwrap();
        }
    });
}
