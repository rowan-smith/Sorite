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

// Semantic fact model (P4-002).

fn fact_at(path: &str, revision: u64, generations: Generations, subject: SymbolId) -> Fact {
    Fact {
        subject: Some(subject),
        relation: Relation::References,
        target: FactTarget::Location(
            FactLocation::new(
                wp(1, path),
                Position {
                    line: 1,
                    character: 2,
                },
                Position {
                    line: 1,
                    character: 6,
                },
                revision,
            )
            .unwrap(),
        ),
        provenance: Provenance {
            source: FactSource::new("sorite.lsp/rust-analyzer", "0.3").unwrap(),
            confidence: Confidence::Derived,
            generations,
        },
    }
}

struct Now {
    generations: Generations,
    revision: Option<u64>,
}

impl Freshness for Now {
    fn generations(&self) -> Generations {
        self.generations
    }
    fn revision(&self, _path: &WorkspacePath) -> Option<u64> {
        self.revision
    }
}

/// Symbol ids validate their parts, compare by value, and a session id
/// holds only for its own provider generation.
#[test]
fn symbol_identities_validate_and_scope() {
    let mut g = Gen(0x5eed_f00d);
    for _ in 0..2000 {
        let provider = g.text(12);
        let value = g.text(20);
        let generation = g.below(4);
        if let Ok(id) = SymbolId::session(&provider, &value, generation) {
            assert!(id.value().len() <= MAX_SYMBOL_ID && !id.value().is_empty());
            assert!(!id.value().chars().any(char::is_control));
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(serde_json::from_str::<SymbolId>(&json).unwrap(), id);
            for p in 0..4 {
                let now = Generations {
                    project: 0,
                    provider: p,
                };
                assert_eq!(id.holds(&now), p == generation);
            }
            let stable = SymbolId::stable(&provider, &value).unwrap();
            assert_eq!(stable.generation(), 0);
            assert!(stable.holds(&Generations {
                project: 7,
                provider: 9
            }));
            assert_ne!(stable, id);
        }
    }
    assert!(SymbolId::stable("p", "").is_err());
    assert!(SymbolId::stable("p", &"x".repeat(MAX_SYMBOL_ID + 1)).is_err());
    assert!(SymbolId::stable("bad provider", "x").is_err());
    assert!(SymbolId::stable(&"p".repeat(MAX_PROVIDER_ID + 1), "x").is_err());
    // Validation also runs on the way in.
    assert!(
        serde_json::from_str::<SymbolId>(r#"{"scope":"stable","provider":"p","value":""}"#)
            .is_err()
    );
}

/// Confidence and tiers are ordered; a tier caps the confidence of what it
/// can say, and relations default to the provider's tier.
#[test]
fn confidence_and_tiers_are_ordered() {
    use Confidence::*;
    let all = [Authoritative, Derived, Approximate, Textual];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a.at_least(*b), i <= j, "{a:?} {b:?}");
        }
    }
    assert!(Tier::None < Tier::LiveQuery && Tier::IndexableExport < Tier::CompilerModel);
    assert_eq!(Tier::None.confidence(), None);
    assert_eq!(Tier::LiveQuery.confidence(), Some(Derived));
    assert_eq!(Tier::CompilerModel.confidence(), Some(Authoritative));
    let tiers = ProviderTiers::uniform(Tier::LiveQuery).with(Relation::Tests, Tier::None);
    assert_eq!(tiers.tier(Relation::Tests), Tier::None);
    assert_eq!(tiers.tier(Relation::Calls), Tier::LiveQuery);
    assert_eq!(
        ProviderTiers::default().tier(Relation::Declares),
        Tier::None
    );
}

/// A fact is current only at its file revision and generations, and a
/// session subject only in its provider generation.
#[test]
fn facts_are_current_only_for_their_revision_and_generations() {
    let mut g = Gen(0xfac7);
    for _ in 0..2000 {
        let made = Generations {
            project: g.below(3),
            provider: g.below(3),
        };
        let revision = g.below(3);
        let session = g.below(2) == 0;
        let subject = if session {
            SymbolId::session("sorite.lsp/x", "s", made.provider).unwrap()
        } else {
            SymbolId::stable("sorite.lsp/x", "s").unwrap()
        };
        let fact = fact_at("src/a.rs", revision, made, subject);
        let now = Now {
            generations: Generations {
                project: g.below(3),
                provider: g.below(3),
            },
            revision: if g.below(5) == 0 {
                None
            } else {
                Some(g.below(3))
            },
        };
        let expected = now.generations == made && now.revision == Some(revision);
        assert_eq!(fact.is_current(&now), expected, "{fact:?}");
        let state = IntelligenceState::of(std::slice::from_ref(&fact), &now, true, "");
        assert_eq!(state == IntelligenceState::Stale, !expected);
    }
    let now = Now {
        generations: Generations::default(),
        revision: Some(1),
    };
    let fact = fact_at(
        "src/a.rs",
        1,
        Generations::default(),
        SymbolId::stable("p", "s").unwrap(),
    );
    assert_eq!(
        IntelligenceState::of(&[fact], &now, false, "indexing"),
        IntelligenceState::Partial("indexing".into())
    );
    assert!(
        FactLocation::new(
            wp(1, "a"),
            Position {
                line: 2,
                character: 0
            },
            Position {
                line: 1,
                character: 0
            },
            0
        )
        .is_err()
    );
}

/// The serialised shape of the fact model is a compatibility promise:
/// a change here is a contract version change (ADR 0099).
#[test]
fn fact_wire_shape_is_stable() {
    let fact = fact_at(
        "src/a.rs",
        3,
        Generations {
            project: 1,
            provider: 2,
        },
        SymbolId::session("sorite.lsp/rust-analyzer", "cart.rs#total", 2).unwrap(),
    );
    let json = serde_json::to_string(&fact).unwrap();
    assert_eq!(
        json,
        r#"{"subject":{"scope":"session","provider":"sorite.lsp/rust-analyzer","value":"cart.rs#total","generation":2},"relation":"references","target":{"kind":"location","value":{"path":{"root":1,"path":"src/a.rs"},"start":{"line":1,"character":2},"end":{"line":1,"character":6},"revision":3}},"provenance":{"source":{"provider":"sorite.lsp/rust-analyzer","version":"0.3"},"confidence":"derived","generations":{"project":1,"provider":2}}}"#
    );
    assert_eq!(serde_json::from_str::<Fact>(&json).unwrap(), fact);
    let tiers = ProviderTiers::uniform(Tier::LiveQuery).with(Relation::Calls, Tier::CompilerModel);
    assert_eq!(
        serde_json::to_string(&tiers).unwrap(),
        r#"{"default":"liveQuery","relations":{"calls":"compilerModel"}}"#
    );
    let hello = HostRequest::Hello {
        accepts: VersionRange::compatible_with(ANALYSIS_HOST_VERSION),
    };
    assert_eq!(
        serde_json::to_string(&hello).unwrap(),
        r#"{"kind":"hello","accepts":{"min":{"major":1,"minor":0},"belowMajor":2}}"#
    );
    let states = [
        IntelligenceState::Ready,
        IntelligenceState::Partial("indexing".into()),
        IntelligenceState::Stale,
        IntelligenceState::Unavailable("no provider".into()),
    ];
    assert_eq!(
        serde_json::to_string(&states).unwrap(),
        r#"[{"state":"ready"},{"state":"partial","reason":"indexing"},{"state":"stale"},{"state":"unavailable","reason":"no provider"}]"#
    );
    for relation in Relation::ALL {
        let json = serde_json::to_string(&relation).unwrap();
        assert_eq!(serde_json::from_str::<Relation>(&json).unwrap(), relation);
    }
}
