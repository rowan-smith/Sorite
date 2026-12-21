//! Navigation results expressed as semantic facts (P4-002): every result
//! type maps, with its confidence and direction, and becomes stale when
//! the document or a generation moves on.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{
    Confidence, Fact, FactSource, FactTarget, Freshness, Generations, IntelligenceState, Position,
    Relation, SymbolId, WorkspacePath,
};
use ide_core::facts::{
    FactMapping, Navigation, located_symbol, location_facts, occurrence_facts, outline_facts,
    symbol_facts,
};
use ide_core::semantics::{
    Hierarchy, LocationItem, LocationList, Occurrences, Outline, OutlineEntry,
};
use ide_core::symbols::{SymbolItem, SymbolSearch};
use ide_core::text::{EditCommand, Utf16Position};
use ide_core::{Ide, IdeOptions};

const CART: &str = "struct Cart;\nimpl Cart {\n    fn total(&self) -> u32 { 0 }\n}\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/cart.rs"), CART).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let root = ide.roots()[0].root().to_path_buf();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn lsp() -> FactMapping {
    FactMapping {
        source: FactSource::new("sorite.lsp/rust-analyzer", "").unwrap(),
        confidence: Confidence::Derived,
        generations: Generations {
            project: 1,
            provider: 4,
        },
    }
}

struct Now<'a> {
    ide: &'a Ide,
    root: &'a Path,
    generations: Generations,
}

impl Freshness for Now<'_> {
    fn generations(&self) -> Generations {
        self.generations
    }
    fn revision(&self, path: &WorkspacePath) -> Option<u64> {
        let file = self.root.join(path.path.as_str());
        self.ide.fact_place(&file).map(|(_, revision)| revision)
    }
}

fn item(path: PathBuf, line: u32, character: u32) -> LocationItem {
    LocationItem {
        path,
        position: Utf16Position { line, character },
        preview: None,
        ..Default::default()
    }
}

fn caret(f: &Fixture) -> SymbolId {
    let (at, _) = f.ide.fact_place(&f.root.join("src/cart.rs")).unwrap();
    located_symbol(
        &lsp(),
        &at,
        Position {
            line: 2,
            character: 7,
        },
    )
    .unwrap()
}

#[test]
fn files_map_to_workspace_paths_and_document_revisions() {
    let mut f = fixture();
    let cart = f.root.join("src/cart.rs");
    let (at, revision) = f.ide.fact_place(&cart).unwrap();
    assert_eq!(at.path.as_str(), "src/cart.rs");
    assert_eq!(revision, 0, "a file that is not open");
    let id = f.ide.open_file(&cart).unwrap();
    let open = f.ide.fact_place(&cart).unwrap().1;
    assert_eq!(open, f.ide.document(id).unwrap().text.revision().0);
    let pos = f
        .ide
        .fact_position(id, CART.find("total").unwrap())
        .unwrap();
    assert_eq!(
        pos,
        Position {
            line: 2,
            character: 7
        }
    );
    f.ide.edit(id, EditCommand::Type("x".into()));
    assert!(f.ide.fact_place(&cart).unwrap().1 > open);
    assert_eq!(f.ide.fact_place(Path::new("/elsewhere/lib.rs")), None);
}

#[test]
fn every_navigation_list_maps_with_its_direction() {
    let f = fixture();
    let at = caret(&f);
    let place = |p: &Path| f.ide.fact_place(p);
    let list = LocationList {
        title: "t".into(),
        references: false,
        items: vec![
            item(f.root.join("src/main.rs"), 0, 3),
            item(PathBuf::from("/usr/lib/rustlib/core/src/ops.rs"), 9, 0),
        ],
        ..Default::default()
    };
    let main_symbol = {
        let (p, _) = f.ide.fact_place(&f.root.join("src/main.rs")).unwrap();
        located_symbol(
            &lsp(),
            &p,
            Position {
                line: 0,
                character: 3,
            },
        )
        .unwrap()
    };
    let cases = [
        (Navigation::Definitions, Relation::Defines, false),
        (Navigation::References, Relation::References, false),
        (Navigation::Implementations, Relation::Implements, true),
        (
            Navigation::Hierarchy(Hierarchy::IncomingCalls),
            Relation::Calls,
            true,
        ),
        (
            Navigation::Hierarchy(Hierarchy::OutgoingCalls),
            Relation::Calls,
            false,
        ),
        (
            Navigation::Hierarchy(Hierarchy::Supertypes),
            Relation::Implements,
            false,
        ),
        (
            Navigation::Hierarchy(Hierarchy::Subtypes),
            Relation::Implements,
            true,
        ),
    ];
    for (navigation, relation, inward) in cases {
        let mapped = location_facts(&list, navigation, &at, &lsp(), &place);
        assert_eq!(mapped.outside, 1, "the standard library is outside");
        for fact in &mapped.facts {
            assert_eq!(fact.provenance.confidence, Confidence::Derived);
        }
        let main = |f: &Fact| match &f.target {
            FactTarget::Location(l) => l.path.path.as_str() == "src/main.rs",
            FactTarget::Symbol(_) => false,
        };
        match navigation {
            Navigation::Definitions | Navigation::References => {
                assert_eq!(mapped.facts.len(), 1);
                let fact = &mapped.facts[0];
                assert_eq!(fact.relation, relation);
                assert_eq!(fact.subject.as_ref(), Some(&at));
                assert!(main(fact));
            }
            _ => {
                assert_eq!(mapped.facts.len(), 2, "{navigation:?}");
                let (declared, related) = (&mapped.facts[0], &mapped.facts[1]);
                assert_eq!(declared.relation, Relation::Declares);
                assert_eq!(declared.subject.as_ref(), Some(&main_symbol));
                assert!(main(declared));
                assert_eq!(related.relation, relation);
                let (subject, object) = if inward {
                    (&main_symbol, &at)
                } else {
                    (&at, &main_symbol)
                };
                assert_eq!(related.subject.as_ref(), Some(subject), "{navigation:?}");
                assert_eq!(related.target, FactTarget::Symbol(object.clone()));
            }
        }
    }
}

#[test]
fn outlines_occurrences_and_symbol_search_map_and_go_stale() {
    let mut f = fixture();
    let cart = f.root.join("src/cart.rs");
    let id = f.ide.open_file(&cart).unwrap();
    let (path, revision) = f.ide.fact_place(&cart).unwrap();
    let revision_now = f.ide.document(id).unwrap().text.revision();
    let total = CART.find("total").unwrap();
    let outline = Outline {
        doc: id,
        revision: revision_now,
        entries: vec![OutlineEntry {
            name: "total".into(),
            detail: None,
            kind: 6,
            range: total - 7..CART.len() - 3,
            selection: total..total + 5,
            depth: 1,
        }],
        truncated: false,
    };
    let position = |offset| f.ide.fact_position(id, offset).unwrap();
    let mapped = outline_facts(&outline, &path, &lsp(), &position);
    assert_eq!(mapped.facts.len(), 1);
    let fact = &mapped.facts[0];
    assert_eq!(fact.relation, Relation::Declares);
    assert_eq!(fact.subject, Some(caret(&f)));
    let FactTarget::Location(location) = &fact.target else {
        panic!("{fact:?}")
    };
    assert_eq!(location.revision, revision);
    assert_eq!(location.start.line, 2);

    let occurrences = Occurrences {
        doc: id,
        revision: revision_now,
        offset: total,
        ranges: vec![(total..total + 5, false)],
    };
    let highlighted = occurrence_facts(&occurrences, &path, &lsp(), &position);
    assert_eq!(highlighted.facts.len(), 1);
    assert_eq!(highlighted.facts[0].subject, None);
    assert_eq!(highlighted.facts[0].relation, Relation::References);

    let search = SymbolSearch {
        query: "total".into(),
        generation: 1,
        items: vec![
            SymbolItem {
                name: "total".into(),
                kind: "method",
                container: Some("Cart".into()),
                path: cart.clone(),
                position: Some(Utf16Position {
                    line: 2,
                    character: 7,
                }),
                external: false,
                server: "rust-analyzer".into(),
                confidence: ide_contracts::Confidence::Derived,
            },
            SymbolItem {
                name: "total".into(),
                kind: "function",
                container: None,
                path: PathBuf::from("/registry/iter.rs"),
                position: None,
                external: true,
                server: "rust-analyzer".into(),
                confidence: ide_contracts::Confidence::Derived,
            },
        ],
        ..SymbolSearch::default()
    };
    let found = symbol_facts(&search, &lsp(), &|p: &Path| f.ide.fact_place(p));
    assert_eq!(found.outside, 1);
    assert_eq!(found.facts.len(), 1);
    assert_eq!(
        found.facts[0].subject, mapped.facts[0].subject,
        "the outline and the search name the same symbol"
    );

    // Current now; stale after an edit, and after a generation moves.
    let mut all = mapped.facts.clone();
    all.extend(highlighted.facts.clone());
    all.extend(found.facts.clone());
    let state = |ide: &Ide, generations| {
        IntelligenceState::of(
            &all,
            &Now {
                ide,
                root: &f.root,
                generations,
            },
            true,
            "",
        )
    };
    assert_eq!(state(&f.ide, lsp().generations), IntelligenceState::Ready);
    let restarted = Generations {
        project: 1,
        provider: 5,
    };
    assert_eq!(state(&f.ide, restarted), IntelligenceState::Stale);
    f.ide.edit(id, EditCommand::Type("x".into()));
    assert_eq!(state(&f.ide, lsp().generations), IntelligenceState::Stale);
}
