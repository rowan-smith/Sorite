//! Property and round-trip tests for the shared contract types. The
//! generator is a small deterministic xorshift, so failures reproduce and
//! no test dependency is needed.

use ide_contracts::*;

struct Gen(u64);

impl Gen {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Text drawn mostly from characters that matter to the grammars.
    fn text(&mut self, max: usize) -> String {
        const ALPHABET: &[char] = &[
            'a', 'b', 'z', '0', '9', '-', '_', '.', '/', 'A', 'Z', ' ', '\\', ':', '\0', 'é',
            '\u{202e}',
        ];
        let len = self.below(max as u64 + 1) as usize;
        (0..len)
            .map(|_| ALPHABET[self.below(ALPHABET.len() as u64) as usize])
            .collect()
    }
}

/// Every accepted id prints back to the same text, deserialises to the same
/// value, and obeys its length bound; arbitrary text never panics.
#[test]
fn identifiers_round_trip_and_never_panic() {
    let mut g = Gen(0x9e37_79b9_7f4a_7c15);
    let mut accepted = [0usize; 4];
    for _ in 0..50_000 {
        let s = g.text(80);
        if let Ok(id) = ExtensionId::parse(&s) {
            accepted[0] += 1;
            assert_eq!(id.as_str(), s);
            assert!(s.len() <= 64 && s.contains('.'));
            assert!(
                s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
            );
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(serde_json::from_str::<ExtensionId>(&json).unwrap(), id);
        }
        if let Ok(id) = QualifiedId::parse(&s) {
            accepted[1] += 1;
            assert_eq!(
                QualifiedId::parse(&format!("{}/{}", id.extension(), id.local())).unwrap(),
                id
            );
        }
        if let Ok(p) = RelPath::parse(&s) {
            accepted[2] += 1;
            assert!(!s.starts_with('/') && !s.contains("//") && !s.contains('\\'));
            assert!(p.parts().all(|part| part != "." && part != ".."));
        }
        if TargetId::parse(&s).is_ok() {
            accepted[3] += 1;
        }
    }
    // Structured inputs, so acceptance is exercised too.
    for _ in 0..5_000 {
        let seg = |g: &mut Gen| {
            let n = 1 + g.below(6) as usize;
            (0..n)
                .map(|_| (b'a' + g.below(26) as u8) as char)
                .collect::<String>()
        };
        let ext = format!("{}.{}", seg(&mut g), seg(&mut g));
        let id = ExtensionId::parse(&ext).unwrap();
        let q = QualifiedId::join(&id, &seg(&mut g)).unwrap();
        assert_eq!(q.extension(), ext);
        let path = format!("{}/{}", seg(&mut g), seg(&mut g));
        assert_eq!(RelPath::parse(&path).unwrap().as_str(), path);
    }
    assert!(accepted.iter().all(|&n| n < 50_000));
}

/// `contains` agrees with the definition for every version in a grid.
#[test]
fn version_ranges_match_their_definition() {
    for min_major in 0..5u16 {
        for min_minor in 0..4u16 {
            for below in 0..7u16 {
                let min = ContractVersion::new(min_major, min_minor);
                let Ok(range) = VersionRange::new(min, below) else {
                    assert!(min_major >= below);
                    continue;
                };
                for major in 0..8u16 {
                    for minor in 0..5u16 {
                        let v = ContractVersion::new(major, minor);
                        let expected = (major, minor) >= (min_major, min_minor) && major < below;
                        assert_eq!(range.contains(v), expected, "{range} {v}");
                    }
                }
                let json = serde_json::to_string(&range).unwrap();
                assert_eq!(serde_json::from_str::<VersionRange>(&json).unwrap(), range);
            }
        }
    }
    assert!(
        VersionRange::compatible_with(ContractVersion::new(1, 0))
            .contains(ContractVersion::new(1, 7))
    );
    assert!(
        !VersionRange::compatible_with(ContractVersion::new(1, 0))
            .contains(ContractVersion::new(2, 0))
    );
}

fn edit(sl: u32, sc: u32, el: u32, ec: u32) -> TextEdit {
    TextEdit {
        start: Position {
            line: sl,
            character: sc,
        },
        end: Position {
            line: el,
            character: ec,
        },
        text: "x".into(),
    }
}

fn wp(root: u64, path: &str) -> WorkspacePath {
    WorkspacePath {
        root: RootId(root),
        path: RelPath::parse(path).unwrap(),
    }
}

fn proposal(changes: Vec<Change>) -> Proposal {
    Proposal {
        title: "Rename".into(),
        source: CallerRecord::User,
        explanation: String::new(),
        evidence: Vec::new(),
        changes,
    }
}

fn text(edits: Vec<TextEdit>) -> Change {
    Change::Text {
        target: TextTarget::Document { doc: DocumentId(1) },
        expect: Expect::Revision { revision: 3 },
        edits,
    }
}

#[test]
fn proposals_refuse_overlapping_edits_and_double_writes() {
    assert!(
        proposal(vec![text(vec![
            edit(0, 0, 0, 3),
            edit(0, 3, 0, 3),
            edit(1, 0, 1, 1)
        ])])
        .validate()
        .is_ok()
    );
    assert!(
        proposal(vec![text(vec![edit(0, 0, 0, 3), edit(0, 2, 0, 5)])])
            .validate()
            .is_err()
    );
    assert!(
        proposal(vec![text(vec![
            edit(0, 0, 5, 0),
            edit(1, 0, 1, 1),
            edit(2, 0, 2, 0)
        ])])
        .validate()
        .is_err()
    );
    assert!(
        proposal(vec![text(vec![edit(0, 5, 0, 1)])])
            .validate()
            .is_err(),
        "reversed"
    );
    assert!(
        proposal(vec![text(vec![]), text(vec![])])
            .validate()
            .is_err(),
        "same target twice"
    );
    assert!(proposal(vec![]).validate().is_err());
    let v = FileVersion { len: 1, hash: 2 };
    let mixed = proposal(vec![
        Change::Move {
            from: wp(1, "a.rs"),
            to: wp(1, "b.rs"),
            expect: v,
        },
        text(vec![edit(0, 0, 0, 1)]),
        Change::CreateFolder { path: wp(1, "new") },
    ]);
    assert!(mixed.validate().is_ok());
    let twice = proposal(vec![
        Change::Create {
            path: wp(1, "b.rs"),
            content: None,
        },
        Change::Move {
            from: wp(1, "a.rs"),
            to: wp(1, "b.rs"),
            expect: v,
        },
    ]);
    assert!(twice.validate().is_err());
    let json = serde_json::to_string(&mixed).unwrap();
    assert_eq!(serde_json::from_str::<Proposal>(&json).unwrap(), mixed);
}

/// Random edit sets: validation agrees with a brute-force pairwise check.
#[test]
fn overlap_check_agrees_with_brute_force() {
    let mut g = Gen(42);
    for _ in 0..20_000 {
        let n = 1 + g.below(5) as usize;
        let edits: Vec<TextEdit> = (0..n)
            .map(|_| {
                let a = Position {
                    line: g.below(3) as u32,
                    character: g.below(4) as u32,
                };
                let b = Position {
                    line: g.below(3) as u32,
                    character: g.below(4) as u32,
                };
                let (start, end) = if a <= b { (a, b) } else { (b, a) };
                TextEdit {
                    start,
                    end,
                    text: String::new(),
                }
            })
            .collect();
        // Two edits overlap when the one that starts first (by start, then
        // end) ends after the other starts.
        let overlap = (0..n).any(|i| {
            (i + 1..n).any(|j| {
                let (a, b) = (&edits[i], &edits[j]);
                let (first, second) = if (a.start, a.end) <= (b.start, b.end) {
                    (a, b)
                } else {
                    (b, a)
                };
                first.end > second.start
            })
        });
        assert_eq!(
            proposal(vec![text(edits.clone())]).validate().is_err(),
            overlap,
            "{edits:?}"
        );
    }
}

/// Every wire type is serialisable and deserialisable (compile time), and
/// a sample of each survives a round trip unchanged.
#[test]
fn wire_types_round_trip() {
    fn wire<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        value: T,
    ) {
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
    }
    let ext = ExtensionId::parse("acme.tools").unwrap();
    let q = QualifiedId::parse("sorite.vcs/git").unwrap();
    let target = ExecutionTarget::Named {
        id: TargetId::parse("wsl-ubuntu").unwrap(),
    };
    wire(ext.clone());
    wire(q.clone());
    wire(ContractId::parse("sorite.vcs.provider").unwrap());
    wire(ContractVersion::new(1, 2));
    wire(Origin::BuiltIn);
    wire(Origin::Extension { id: ext.clone() });
    wire(Origin::External {
        adapter: q.clone(),
        name: "tool".into(),
    });
    wire(ProviderHeader {
        id: q.clone(),
        contract: ContractId::parse("sorite.vcs.provider").unwrap(),
        version: ContractVersion::new(1, 0),
        origin: Origin::BuiltIn,
        target: target.clone(),
    });
    wire(AccessClass::Query(Sensitivity::Content));
    wire(AccessClass::Privileged(Privilege::Network));
    wire(AccessClass::Event);
    wire(Scope {
        root: RootId(1),
        epoch: 4,
    });
    wire(Budget {
        max_input_bytes: 1,
        max_output_bytes: 2,
        max_items: 3,
        time: TimeBudget { millis: 4 },
    });
    wire(CancelRequest { ticket: 9 });
    wire(CallerRecord::Agent {
        run: 1,
        provider: "p".into(),
        model: "m".into(),
    });
    wire(ResourceId {
        target: target.clone(),
        place: Place::Workspace {
            root: RootId(2),
            path: RelPath::parse("src/a.rs").unwrap(),
        },
    });
    wire(Place::Loose { id: LooseFileId(3) });
    wire(Place::Application {
        file: AppFileKind::Settings,
        name: "settings.toml".into(),
    });
    wire(Invalidation::VcsDiff {
        documents: vec![DocumentId(1)],
    });
    wire(Invalidation::Registry {
        registry: RegistryKind::Commands,
    });
    wire(Invalidation::Resync { target });
    wire(ContractError::Denied {
        reason: "untrusted".into(),
        needs: Some("trust".into()),
    });
    wire(ContractError::Stale);
    // Malformed data is refused on the way in.
    assert!(serde_json::from_str::<ExtensionId>("\"Bad\"").is_err());
    assert!(serde_json::from_str::<RelPath>("\"../x\"").is_err());
    assert!(serde_json::from_str::<ResourceId>(r#"{"target":{"kind":"local"},"place":{"kind":"workspace","root":1,"path":"/etc/passwd"}}"#).is_err());
}

/// A caller's record is readable; the caller itself only comes from the
/// host (see the compile-fail examples in the crate documentation).
#[test]
fn caller_records_carry_identity_only() {
    let ext = ExtensionId::parse("acme.tools").unwrap();
    assert_eq!(
        Caller::Extension(ide_contracts::InstallId::new("local-1", ext.clone())).record(),
        CallerRecord::Extension { id: ext }
    );
    assert_eq!(
        Caller::FirstParty("vcs").record(),
        CallerRecord::FirstParty {
            feature: "vcs".into()
        }
    );
}
