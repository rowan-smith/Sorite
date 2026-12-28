//! P4-006: the symbol index. Symbol search finds declarations with no
//! language server running, labels them approximate, lists only types in
//! the Classes scope, reads unsaved buffers instead of their stored
//! entries, follows file changes, and turns off with its setting.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::symbols::{Confidence, SYNTAX_SOURCE, SymbolScope, SymbolSearch};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    write(
        &root,
        "src/orders.rs",
        "pub struct Order {\n    pub id: u64,\n}\n\nimpl Order {\n    pub fn total(&self) -> i64 { 0 }\n}\n",
    );
    write(
        &root,
        "pricing/rules.py",
        "class PriceRule:\n    def apply(self, order):\n        return order\n\ndef order_total(order):\n    return 0\n",
    );
    write(
        &root,
        "web/cart.ts",
        "export interface OrderLine { sku: string }\nexport function orderCount(): number { return 0 }\n",
    );
    write(&root, "notes.txt", "struct NotCode {}\n");
    Fixture {
        _dir: dir,
        base,
        root,
    }
}

fn ide(f: &Fixture, config: &str) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join(config))));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn indexed(f: &Fixture, config: &str) -> Ide {
    let mut ide = ide(f, config);
    until(&mut ide, "indexing", |i| {
        i.indexing_status().is_some() && i.indexing_idle()
    });
    ide
}

fn symbols(ide: &mut Ide, query: &str, scope: SymbolScope) -> SymbolSearch {
    ide.request_symbols(query, scope).unwrap();
    until(ide, "the symbol index", |i| {
        i.workspace_symbols()
            .is_some_and(|s| !s.index_pending && s.pending == 0)
    });
    ide.workspace_symbols().unwrap().clone()
}

/// `(name, kind, file name)` of each result.
fn names(s: &SymbolSearch) -> Vec<(String, &'static str, String)> {
    s.items
        .iter()
        .map(|i| {
            (
                i.name.clone(),
                i.kind,
                i.path.file_name().unwrap().to_string_lossy().into_owned(),
            )
        })
        .collect()
}

#[test]
fn symbol_search_answers_from_syntax_with_no_server_running() {
    let f = fixture();
    let mut ide = indexed(&f, "config");
    assert!(ide.symbol_index_enabled(), "on by default");
    let s = symbols(&mut ide, "order", SymbolScope::All);
    assert_eq!(s.servers, 0, "no server was started for it");
    assert!(s.index_used);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let found = names(&s);
    for expected in [
        ("Order", "struct", "orders.rs"),
        ("order_total", "function", "rules.py"),
        ("OrderLine", "interface", "cart.ts"),
        ("orderCount", "function", "cart.ts"),
    ] {
        assert!(
            found
                .iter()
                .any(|(n, k, p)| (n.as_str(), *k, p.as_str()) == expected),
            "{expected:?} in {found:?}"
        );
    }
    assert!(
        !found.iter().any(|(n, _, _)| n == "NotCode"),
        "text files are not read"
    );
    assert!(
        s.items
            .iter()
            .all(|i| i.confidence == Confidence::Approximate
                && i.server == SYNTAX_SOURCE
                && !i.external)
    );
    let order = s.items.iter().find(|i| i.name == "Order").unwrap();
    let at = order.position.unwrap();
    assert_eq!((at.line, at.character), (0, 11));
    let total = symbols(&mut ide, "total", SymbolScope::All);
    let method = total.items.iter().find(|i| i.name == "total").unwrap();
    assert_eq!(method.kind, "method");
    assert_eq!(method.container.as_deref(), Some("Order"));

    // Opening a result goes to the name.
    let at = total.items.iter().position(|i| i.name == "total").unwrap();
    ide.open_workspace_symbol(total.generation, at).unwrap();

    // The Classes scope lists types only.
    let types = symbols(&mut ide, "order", SymbolScope::Types);
    let found = names(&types);
    assert!(
        found
            .iter()
            .all(|(_, k, _)| matches!(*k, "struct" | "interface" | "class"))
    );
    assert!(found.iter().any(|(n, _, _)| n == "Order"));
    assert!(found.iter().any(|(n, _, _)| n == "OrderLine"));
    assert!(!found.iter().any(|(n, _, _)| n == "order_total"));
}

#[test]
fn unsaved_buffers_and_file_changes_are_followed() {
    let f = fixture();
    let mut ide = indexed(&f, "config");
    // An unsaved edit answers instead of the stored entries.
    let id = ide.open_file(&f.root.join("src/orders.rs")).unwrap();
    ide.edit(
        id,
        EditCommand::Type("pub enum Shipment { Ground }\n".into()),
    );
    let s = symbols(&mut ide, "shipment", SymbolScope::All);
    assert_eq!(names(&s), [("Shipment".into(), "enum", "orders.rs".into())]);
    // So does the next one: nothing of the revision before is kept.
    ide.edit(id, EditCommand::Type("pub enum Parcel { Small }\n".into()));
    let s = symbols(&mut ide, "parcel", SymbolScope::All);
    assert_eq!(names(&s), [("Parcel".into(), "enum", "orders.rs".into())]);
    ide.undo(id);
    let s = symbols(&mut ide, "parcel", SymbolScope::All);
    assert!(s.items.is_empty(), "{:?}", names(&s));
    // The stored Order of that file is not listed twice.
    let s = symbols(&mut ide, "Order", SymbolScope::Types);
    assert_eq!(
        s.items.iter().filter(|i| i.name == "Order").count(),
        1,
        "{:?}",
        names(&s)
    );

    // A file written on disk is indexed and found.
    write(&f.root, "src/invoice.rs", "pub struct Invoice;\n");
    until(&mut ide, "the new file", |i| {
        i.indexing_idle()
            && i.index_reader().is_some_and(|r| {
                r.file_entries("sorite.declarations", &f.root.join("src/invoice.rs"))
                    .is_ok_and(|e| !e.is_empty())
            })
    });
    let s = symbols(&mut ide, "invoice", SymbolScope::All);
    assert_eq!(
        names(&s),
        [("Invoice".into(), "struct", "invoice.rs".into())]
    );

    // A deleted file's declarations go.
    fs::remove_file(f.root.join("src/invoice.rs")).unwrap();
    until(&mut ide, "the deletion", |i| {
        i.indexing_idle()
            && i.index_reader().is_some_and(|r| {
                r.file_entries("sorite.declarations", &f.root.join("src/invoice.rs"))
                    .is_ok_and(|e| e.is_empty())
            })
    });
    let s = symbols(&mut ide, "invoice", SymbolScope::All);
    assert!(s.items.is_empty(), "{:?}", names(&s));
}

/// The hint does not depend on whether the index was ready first.
#[test]
fn an_empty_answer_of_the_index_says_that_no_server_was_asked() {
    let f = fixture();
    let mut ide = indexed(&f, "config-empty");
    let s = symbols(&mut ide, "zzzabsent", SymbolScope::All);
    assert!(
        s.index_used && s.items.is_empty() && s.servers == 0,
        "{s:?}"
    );
    assert!(
        matches!(&s.errors[..], [why] if why.contains("No running language server")),
        "{:?}",
        s.errors
    );
    let s = symbols(&mut ide, "order", SymbolScope::All);
    assert!(!s.items.is_empty() && s.errors.is_empty(), "{s:?}");
}

#[test]
fn the_setting_turns_the_index_off_and_on() {
    let f = fixture();
    let mut ide = indexed(&f, "config-toggle");
    ide.set_symbol_index(false).unwrap();
    assert!(!ide.symbol_index_enabled());
    ide.request_symbols("order", SymbolScope::All).unwrap();
    let s = ide.workspace_symbols().unwrap();
    assert!(
        !s.index_pending && !s.index_used,
        "nothing asked of the index"
    );
    assert_eq!(
        s.errors.len(),
        1,
        "says that no server answers: {:?}",
        s.errors
    );

    ide.set_symbol_index(true).unwrap();
    until(&mut ide, "indexing", |i| {
        i.indexing_status().is_some() && i.indexing_idle()
    });
    let s = symbols(&mut ide, "order", SymbolScope::All);
    assert!(s.items.iter().any(|i| i.name == "Order"));

    // Saved: a new session starts with the setting as left.
    ide.set_symbol_index(false).unwrap();
    drop(ide);
    let again = ide_reopen(&f, "config-toggle");
    assert!(!again.symbol_index_enabled());
}

fn ide_reopen(f: &Fixture, config: &str) -> Ide {
    ide(f, config)
}

#[test]
fn a_new_query_drops_the_old_lookup() {
    let f = fixture();
    let mut ide = indexed(&f, "config");
    ide.request_symbols("order", SymbolScope::All).unwrap();
    let first = ide.workspace_symbols().unwrap().generation;
    let s = symbols(&mut ide, "PriceRule", SymbolScope::All);
    assert!(s.generation > first);
    assert_eq!(s.query, "PriceRule");
    assert_eq!(
        names(&s),
        [("PriceRule".into(), "class", "rules.py".into())]
    );
    ide.clear_workspace_symbols();
    assert!(ide.workspace_symbols().is_none());
}

/// Measurement (ignored, P4H-009): a query typed letter by letter while a
/// 900 KB file has unsaved changes, and what indexing it costs once it is
/// saved. Linux, `cargo test -p ide-core --features testing --release
/// --test symbol_index large_unsaved -- --ignored --nocapture`
#[cfg(target_os = "linux")]
#[test]
#[ignore = "a measurement"]
fn measure_lookups_with_a_large_unsaved_file() {
    let ticks = || {
        let stat = fs::read_to_string("/proc/self/stat").unwrap();
        let rest = stat.rsplit(") ").next().unwrap();
        let field = |n: usize| rest.split(' ').nth(n).unwrap().parse::<u64>().unwrap();
        (field(11) + field(12)) * 10
    };
    let report = |what: &str, mut all: Vec<f64>| {
        all.sort_by(f64::total_cmp);
        let p95 = all[all.len() * 95 / 100];
        eprintln!(
            "{what}: median {:.2} ms, p95 {p95:.2} ms",
            all[all.len() / 2]
        );
    };
    let f = fixture();
    let mut text = String::new();
    let mut n = 0;
    while text.len() < 900 * 1024 {
        text += &format!(
            "/// Part {n}.\npub struct Part{n} {{ size: usize }}\nimpl Part{n} {{\n    pub fn size(&self) -> usize {{ self.size * 2 }}\n}}\n"
        );
        n += 1;
    }
    write(&f.root, "src/large.rs", &text);
    let mut ide = indexed(&f, "config-large");
    let path = f.root.join("src/large.rs");
    let id = ide.open_file(&path).unwrap();
    let (mut asked, mut answered, mut cpu) = (Vec::new(), Vec::new(), 0);
    for round in 0..10 {
        ide.edit(id, EditCommand::Type(format!("pub struct Fresh{round};\n")));
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        let before = ticks();
        for end in 1..=6 {
            let started = Instant::now();
            ide.request_symbols(&"Part12"[..end], SymbolScope::All)
                .unwrap();
            asked.push(started.elapsed().as_secs_f64() * 1000.0);
            while ide.workspace_symbols().unwrap().index_pending {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_micros(200));
            }
            answered.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        cpu += ticks() - before;
    }
    report("owner thread for one letter", asked);
    report("until the answer", answered);
    eprintln!("processor time for six letters: {} ms", cpu / 10);
    cpu = 0;
    for round in 0..10 {
        ide.edit(id, EditCommand::Type(format!("pub struct Saved{round};\n")));
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        let before = ticks();
        ide.save(id).unwrap();
        // It waits until nobody types. Looking for the name meanwhile would
        // cost more than indexing it.
        for idle in [false, true] {
            while ide.indexing_idle() != idle {
                std::thread::sleep(Duration::from_millis(5));
                ide.poll(Instant::now());
            }
        }
        cpu += ticks() - before;
        let name = format!("Saved{round}");
        let entries = ide.index_reader().unwrap();
        let entries = entries.file_entries("sorite.declarations", &path).unwrap();
        let has = |v: &[u8]| v.windows(name.len()).any(|w| w == name.as_bytes());
        assert!(entries.iter().any(|(_, v)| has(v)), "{name}");
    }
    eprintln!("processor time to index it when saved: {} ms", cpu / 10);
}

/// Measurement (ignored): index a corpus entry and report declarations,
/// disk and memory per thousand declarations, and lookup time.
/// `SORITE_SYMBOL_CORPUS=<folder> cargo test -p ide-core --features testing
/// --release --test symbol_index measure -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_symbol_index_on_a_corpus_entry() {
    let Some(corpus) = std::env::var_os("SORITE_SYMBOL_CORPUS") else {
        eprintln!("SORITE_SYMBOL_CORPUS not set");
        return;
    };
    let corpus = PathBuf::from(corpus);
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let started = Instant::now();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&corpus).unwrap();
    until(&mut ide, "indexing", |i| {
        i.indexing_status().is_some() && i.indexing_idle()
    });
    let built = started.elapsed();
    let mut total = 0usize;
    let mut files = 0usize;
    let mut stack = vec![corpus.clone()];
    let reader = ide.index_reader().unwrap();
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if !p.ends_with(".git") && !p.ends_with("target") && !p.ends_with("node_modules") {
                    stack.push(p);
                }
            } else if let Ok(entries) = reader.file_entries("sorite.declarations", &p)
                && !entries.is_empty()
            {
                files += 1;
                total += entries.len();
            }
        }
    }
    let size = ide
        .index_store()
        .map(|s| s.size())
        .map(|s| format!("{s:?}"));
    eprintln!(
        "corpus {}: {files} files with declarations, {total} declarations, built in {built:?}, store {size:?}",
        corpus.display()
    );
    for q in ["new", "Order", "parse", "x", "Iterator"] {
        let t = Instant::now();
        let s = symbols(&mut ide, q, SymbolScope::All);
        eprintln!(
            "lookup {q:>8}: {} results{} in {:?}",
            s.items.len(),
            if s.truncated { " (truncated)" } else { "" },
            t.elapsed()
        );
    }
}

// --- Provider-exported facts ------------------------------------------------

use ide_contracts::{
    Fact, FactLocation, FactSource, FactTarget, Generations, Position, Provenance, Relation,
    SymbolId,
};
use ide_core::indexing::provider_facts::{self, ExportedDeclaration, FactExport};

const PROVIDER: &str = "sorite.rust/analysis";

fn at(ide: &Ide, path: &Path, line: u32, character: u32) -> FactTarget {
    let (place, revision) = ide.fact_place(path).unwrap();
    let p = Position { line, character };
    FactTarget::Location(FactLocation::new(place, p, p, revision).unwrap())
}

fn fact(gens: Generations, symbol: &str, relation: Relation, target: FactTarget) -> Fact {
    Fact {
        subject: Some(SymbolId::stable(PROVIDER, symbol).unwrap()),
        relation,
        target,
        provenance: Provenance {
            source: FactSource::new(PROVIDER, "1.0").unwrap(),
            confidence: Confidence::Authoritative,
            generations: gens,
        },
    }
}

fn export(ide: &Ide, root: &Path, gens: Generations) -> FactExport {
    let orders = root.join("src/orders.rs");
    let rules = root.join("pricing/rules.py");
    FactExport {
        source: FactSource::new(PROVIDER, "1.0").unwrap(),
        generations: gens,
        declarations: vec![
            // The same place the syntax index found.
            ExportedDeclaration {
                name: "Order".into(),
                kind: "struct".into(),
                container: None,
                fact: fact(
                    gens,
                    "shop::Order",
                    Relation::Declares,
                    at(ide, &orders, 0, 11),
                ),
            },
            // One only the provider knows (a macro expansion, say).
            ExportedDeclaration {
                name: "OrderBuilder".into(),
                kind: "struct".into(),
                container: None,
                fact: fact(
                    gens,
                    "shop::OrderBuilder",
                    Relation::Declares,
                    at(ide, &orders, 4, 5),
                ),
            },
        ],
        references: vec![fact(
            gens,
            "shop::Order",
            Relation::References,
            at(ide, &rules, 1, 21),
        )],
    }
}

#[test]
fn provider_exports_are_merged_and_never_shown_once_stale() {
    let f = fixture();
    let mut ide = indexed(&f, "config");
    let store = ide.index_store().unwrap();
    let gens = Generations {
        project: 3,
        provider: 1,
    };
    let done = provider_facts::ingest(&store, &export(&ide, &f.root, gens)).unwrap();
    assert_eq!((done.declarations, done.references), (2, 1));

    let s = symbols(&mut ide, "Order", SymbolScope::Types);
    let order: Vec<_> = s.items.iter().filter(|i| i.name == "Order").collect();
    assert_eq!(order.len(), 1, "one Order, not two");
    assert_eq!(order[0].confidence, Confidence::Authoritative);
    assert_eq!(order[0].server, PROVIDER);
    let builder = s.items.iter().find(|i| i.name == "OrderBuilder").unwrap();
    assert_eq!(builder.confidence, Confidence::Authoritative);
    assert_eq!(builder.position.unwrap().line, 4);

    // References: the exported one, then textual candidates elsewhere.
    ide.request_references_by_name("Order").unwrap();
    until(&mut ide, "references", |i| {
        i.references_by_name().is_some_and(|r| !r.pending)
    });
    let r = ide.references_by_name().unwrap().clone();
    assert_eq!(r.error, None);
    assert_eq!(r.items[0].confidence, Confidence::Authoritative);
    assert!(r.items[0].path.ends_with("pricing/rules.py"));
    assert!(
        r.items[1..]
            .iter()
            .all(|i| i.confidence == Confidence::Textual)
    );
    assert!(
        r.items
            .iter()
            .any(|i| i.path.ends_with("src/orders.rs") && i.confidence == Confidence::Textual),
        "{r:?}"
    );

    // The project generation moves: nothing the provider exported shows.
    provider_facts::set_generations(
        &store,
        PROVIDER,
        Generations {
            project: 4,
            provider: 1,
        },
    )
    .unwrap();
    let s = symbols(&mut ide, "Order", SymbolScope::Types);
    assert!(
        !s.items.iter().any(|i| i.name == "OrderBuilder"),
        "stale fact shown"
    );
    let order = s.items.iter().find(|i| i.name == "Order").unwrap();
    assert_eq!(order.confidence, Confidence::Approximate, "back to syntax");
    ide.request_references_by_name("Order").unwrap();
    until(&mut ide, "references", |i| {
        i.references_by_name().is_some_and(|r| !r.pending)
    });
    let r = ide.references_by_name().unwrap();
    assert!(r.items.iter().all(|i| i.confidence == Confidence::Textual));
    assert!(r.stale > 0);

    // A new export under the current generations shows again.
    let gens = Generations {
        project: 4,
        provider: 1,
    };
    provider_facts::ingest(&store, &export(&ide, &f.root, gens)).unwrap();
    let s = symbols(&mut ide, "OrderBuilder", SymbolScope::All);
    assert_eq!(s.items.len(), 1);
}

#[test]
fn malformed_exports_are_refused_whole() {
    let f = fixture();
    let ide = indexed(&f, "config");
    let store = ide.index_store().unwrap();
    let gens = Generations {
        project: 1,
        provider: 1,
    };
    let good = export(&ide, &f.root, gens);

    let mut wrong_relation = good.clone();
    wrong_relation.declarations[0].fact.relation = Relation::Calls;
    let mut other_generation = good.clone();
    other_generation.references[0]
        .provenance
        .generations
        .project = 9;
    let mut textual = good.clone();
    textual.declarations[1].fact.provenance.confidence = Confidence::Textual;
    let mut no_location = good.clone();
    no_location.references[0].target = FactTarget::Symbol(SymbolId::stable(PROVIDER, "x").unwrap());
    let mut bad_kind = good.clone();
    bad_kind.declarations[0].kind = "widget".into();
    let mut bad_name = good.clone();
    bad_name.declarations[0].name = "a\nb".into();
    for (what, e) in [
        ("relation", wrong_relation),
        ("generation", other_generation),
        ("textual", textual),
        ("location", no_location),
        ("kind", bad_kind),
        ("name", bad_name),
    ] {
        assert!(
            provider_facts::ingest(&store, &e).is_err(),
            "{what} accepted"
        );
    }
    // Nothing was stored by the refused ones.
    let none = provider_facts::read_current(
        &store,
        &mut |_| true,
        &[],
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert!(none.declarations.is_empty());
}

#[test]
fn references_by_name_need_an_identifier_and_label_text_matches() {
    let f = fixture();
    let mut ide = indexed(&f, "config");
    assert!(ide.request_references_by_name("a b").is_err());
    assert!(ide.request_references_by_name("").is_err());
    ide.request_references_by_name("order").unwrap();
    until(&mut ide, "references", |i| {
        i.references_by_name().is_some_and(|r| !r.pending)
    });
    let r = ide.references_by_name().unwrap();
    // Whole word, case-sensitive: `order` in rules.py, not `Order`.
    assert!(!r.items.is_empty());
    assert!(r.items.iter().all(|i| i.confidence == Confidence::Textual
        && i.path.ends_with("pricing/rules.py")
        && i.preview.as_deref().is_some_and(|p| p.contains("order"))));
    ide.clear_references_by_name();
    assert!(ide.references_by_name().is_none());
}

/// P4-011: names in an AI answer resolve through the symbol index across
/// the workspace: one declaration is a link, several are a choice, a
/// qualifier picks by container, a folder whose sharing is off offers
/// nothing, the answer is refused once anything it read changed, and the
/// links are bounded.
#[test]
fn answer_names_resolve_workspace_wide_through_the_symbol_index() {
    use ide_core::ai_links::{AnswerLink, MAX_LINKS, SymbolLinks};
    let f = fixture();
    write(
        &f.root,
        "src/report.rs",
        "pub fn total() -> i64 {\n    0\n}\n",
    );
    let mut ide = indexed(&f, "config");
    let resolve = |ide: &mut Ide, text: &str| -> SymbolLinks {
        let lookup = ide.request_answer_symbol_links(text).unwrap();
        let mut state = SymbolLinks::Pending;
        until(ide, "the links", |i| {
            state = i.answer_symbol_links(&lookup);
            state != SymbolLinks::Pending
        });
        state
    };
    let SymbolLinks::Ready(links) = resolve(
        &mut ide,
        "Call `order_total`, then `total`, or `Order::total()`; not `Missing`.",
    ) else {
        panic!("not ready")
    };
    assert_eq!(links.len(), 3, "{links:?}");
    assert_eq!(
        links[0],
        AnswerLink::Symbol {
            text: "order_total".into(),
            path: f.root.join("pricing/rules.py"),
            line: 5
        }
    );
    let AnswerLink::Choice {
        text,
        places,
        truncated,
    } = &links[1]
    else {
        panic!("{:?}", links[1])
    };
    assert_eq!(text, "total");
    assert!(!truncated);
    let mut found: Vec<(String, u32, Option<&str>)> = places
        .iter()
        .map(|p| {
            (
                p.path.file_name().unwrap().to_string_lossy().into_owned(),
                p.line,
                p.container.as_deref(),
            )
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            ("orders.rs".to_owned(), 6, Some("Order")),
            ("report.rs".to_owned(), 1, None),
        ]
    );
    assert_eq!(
        links[2],
        AnswerLink::Symbol {
            text: "Order::total()".into(),
            path: f.root.join("src/orders.rs"),
            line: 6
        }
    );

    // An edit after the question: the answer is stale.
    let lookup = ide.request_answer_symbol_links("`order_total`").unwrap();
    let doc = ide.open_file(&f.root.join("src/report.rs")).unwrap();
    ide.edit(doc, EditCommand::Insert("\n".into()));
    assert_eq!(ide.answer_symbol_links(&lookup), SymbolLinks::Stale);

    // Sharing off: the folder offers nothing.
    ide.set_workspace_sharing(false).unwrap();
    assert_eq!(
        resolve(&mut ide, "`order_total` and `total`"),
        SymbolLinks::Ready(Vec::new())
    );
    ide.set_workspace_sharing(true).unwrap();

    // Bounded.
    let many: String = (0..(MAX_LINKS + 10))
        .map(|i| format!("`name{i}` "))
        .collect::<String>()
        + "`order_total`";
    match resolve(&mut ide, &many) {
        SymbolLinks::Ready(links) => assert!(links.len() <= MAX_LINKS),
        other => panic!("{other:?}"),
    }
}

/// P4-012: Show Related Symbols lists every declaration with the name at
/// the caret, labelled approximate (a name match).
#[test]
fn related_symbols_list_every_declaration_with_the_name() {
    use ide_core::semantics::ResultClass;
    let f = fixture();
    write(
        &f.root,
        "src/report.rs",
        "pub fn total() -> i64 {\n    0\n}\n",
    );
    let mut ide = indexed(&f, "config");
    let doc = ide.open_file(&f.root.join("src/report.rs")).unwrap();
    let at = ide
        .document(doc)
        .unwrap()
        .text
        .text()
        .to_string()
        .find("total")
        .unwrap()
        + 2;
    ide.set_selection(doc, ide_core::text::Selection::caret(at));
    ide.show_related_symbols(doc).unwrap();
    until(&mut ide, "the related symbols", |i| i.locations().is_some());
    let list = ide.locations().unwrap();
    assert_eq!(list.title, "2 declarations named total");
    let mut found: Vec<(String, u32, Option<&str>)> = list
        .items
        .iter()
        .map(|i| {
            (
                i.path.file_name().unwrap().to_string_lossy().into_owned(),
                i.position.line,
                i.preview.as_deref(),
            )
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            ("orders.rs".to_owned(), 5, Some("method in Order")),
            ("report.rs".to_owned(), 0, Some("function")),
        ]
    );
    assert!(
        list.items
            .iter()
            .all(|i| i.class == ResultClass::Approximate)
    );
    assert!(list.partial[0].contains("Matched by name"));
}

/// P4-040: what was found belongs to the folders it was found in. Another
/// folder never shows it; adding a folder or moving one keeps it.
#[test]
fn results_go_with_the_folder_they_were_found_in() {
    use ide_core::search::{SearchLimits, SearchQuery, SearchState};
    let f = fixture();
    let mut ide = indexed(&f, "config");
    let other = f.base.join("other");
    write(&other, "readme.txt", "nothing here\n");
    let ask = |ide: &mut Ide| {
        ide.request_symbols("order", SymbolScope::All).unwrap();
        ide.request_references_by_name("Order").unwrap();
        let query = SearchQuery {
            pattern: "order".into(),
            ..SearchQuery::default()
        };
        ide.search_workspace(&query, SearchLimits::default())
            .unwrap();
    };
    let shown = |ide: &Ide| {
        (
            ide.workspace_symbols().is_some_and(|s| !s.items.is_empty()),
            (ide.references_by_name()).is_some_and(|r| !r.items.is_empty()),
            matches!(ide.search_state(), SearchState::Done(o) if !o.hits.is_empty()),
        )
    };
    ask(&mut ide);
    until(&mut ide, "all three", |i| shown(i) == (true, true, true));
    ide.add_roots(vec![other.clone()]).unwrap();
    until(&mut ide, "the second folder", |i| i.roots().len() == 2);
    let id = ide.roots()[1].id();
    ide.move_root(id, 0).unwrap();
    assert_eq!(shown(&ide), (true, true, true), "another folder beside it");
    ide.remove_root(id).unwrap();
    // Language servers may have gone with the folder, and symbols are
    // asked of them: those are asked again.
    let (_, references, text) = shown(&ide);
    assert!(references && text, "nothing was found there");

    ide.open_workspace(&other).unwrap();
    assert_eq!(
        shown(&ide),
        (false, false, false),
        "found in the old folder"
    );
    // Asked just before the folder goes: the late answers are dropped.
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "indexing", Ide::indexing_idle);
    ask(&mut ide);
    ide.open_workspace(&other).unwrap();
    for _ in 0..20 {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
    assert_eq!(shown(&ide), (false, false, false), "late answers");
}
