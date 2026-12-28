//! The model built from synthetic contributions: nested, overlapping and
//! cyclic structures, membership, exclusions and bounds.

use super::*;
use ide_languages::project_model::ProjectReference;
use ide_languages::provider::ProjectTarget;

fn root() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\w")
    } else {
        PathBuf::from("/w")
    }
}

fn project(rel: &str, facts: ProjectFacts) -> ProjectDescriptor {
    ProjectDescriptor {
        id: format!("t#{rel}"),
        provider: ProviderId::parse("test.t/p").unwrap(),
        root: if rel == "." { root() } else { root().join(rel) },
        language: LanguageId::new("t"),
        targets: Vec::new(),
        toolchain: None,
        model: facts,
    }
}

fn set(kind: SourceSetKind, rel: &str) -> SourceSet {
    SourceSet {
        kind,
        path: root().join(rel),
        target: None,
    }
}

fn reference(rel: &str) -> ProjectReference {
    ProjectReference {
        kind: ReferenceKind::Project,
        path: root().join(rel),
    }
}

fn build(projects: Vec<ProjectDescriptor>) -> ProjectModel {
    let report = DiscoveryReport {
        projects,
        tasks: Vec::new(),
        failures: Vec::new(),
        truncated: false,
    };
    ProjectModel::build(&report, &[(RootId(1), root())])
}

fn ids(model: &ProjectModel, path: &Path) -> Vec<String> {
    model
        .membership(path)
        .iter()
        .map(|m| model.projects[m.project].id().to_owned())
        .collect()
}

#[test]
fn nested_default_layouts_do_not_claim_each_others_files() {
    let model = build(vec![
        project(".", ProjectFacts::default()),
        project("inner", ProjectFacts::default()),
        project("inner/deeper", ProjectFacts::default()),
    ]);
    assert_eq!(ids(&model, &root().join("a.t")), ["t#."]);
    assert_eq!(ids(&model, &root().join("inner/b.t")), ["t#inner"]);
    assert_eq!(
        ids(&model, &root().join("inner/deeper/c.t")),
        ["t#inner/deeper"]
    );
    assert_eq!(model.projects[0].nested, [1]);
    assert_eq!(model.projects[1].nested, [2]);
    assert_eq!(model.projects[0].root_id, Some(RootId(1)));
}

#[test]
fn a_file_in_two_projects_lists_both_closest_first() {
    let shared = ProjectFacts {
        source_sets: vec![
            set(SourceSetKind::Main, "a/src"),
            set(SourceSetKind::Main, "shared"),
        ],
        ..ProjectFacts::default()
    };
    let other = ProjectFacts {
        source_sets: vec![
            set(SourceSetKind::Main, "b/src"),
            set(SourceSetKind::Main, "shared/linked"),
        ],
        ..ProjectFacts::default()
    };
    let model = build(vec![project("a", shared), project("b", other)]);
    let file = root().join("shared/linked/x.t");
    assert_eq!(ids(&model, &file), ["t#b", "t#a"]);
    assert_eq!(ids(&model, &root().join("shared/y.t")), ["t#a"]);
    assert_eq!(
        model.edges,
        [ModelEdge {
            from: 0,
            to: 1,
            kind: EdgeKind::SharedSource
        }]
    );
    // Same folder listed by both: a shared-source edge.
    let model = build(vec![
        project(
            "a",
            ProjectFacts {
                source_sets: vec![set(SourceSetKind::Main, "common")],
                ..ProjectFacts::default()
            },
        ),
        project(
            "b",
            ProjectFacts {
                source_sets: vec![set(SourceSetKind::Main, "common")],
                ..ProjectFacts::default()
            },
        ),
    ]);
    assert_eq!(ids(&model, &root().join("common/z.t")), ["t#a", "t#b"]);
    assert_eq!(
        model.edges,
        [ModelEdge {
            from: 0,
            to: 1,
            kind: EdgeKind::SharedSource
        }]
    );
}

#[test]
fn test_and_generated_source_sets_and_exclusions() {
    let facts = ProjectFacts {
        source_sets: vec![
            set(SourceSetKind::Main, "p/src"),
            set(SourceSetKind::Test, "p/tests"),
            set(SourceSetKind::Generated, "p/src/gen"),
        ],
        exclusions: vec![root().join("p/src/vendored")],
        ..ProjectFacts::default()
    };
    let model = build(vec![project("p", facts)]);
    let kind = |rel: &str| model.membership(&root().join(rel)).first().map(|m| m.kind);
    assert_eq!(kind("p/src/a.t"), Some(SourceSetKind::Main));
    assert_eq!(kind("p/tests/a.t"), Some(SourceSetKind::Test));
    assert_eq!(kind("p/src/gen/a.t"), Some(SourceSetKind::Generated));
    assert_eq!(kind("p/src/vendored/a.t"), None);
    assert_eq!(kind("p/README.t"), None, "outside every source set");
    assert_eq!(
        model.file_classification(&root().join("p/tests/a.t")),
        Some("role.test")
    );
    assert_eq!(
        model.file_classification(&root().join("p/src/gen/a.t")),
        Some("role.generated")
    );
}

#[test]
fn cyclic_references_terminate_and_are_reported() {
    let model = build(vec![
        project(
            "a",
            ProjectFacts {
                references: vec![reference("b")],
                ..ProjectFacts::default()
            },
        ),
        project(
            "b",
            ProjectFacts {
                references: vec![reference("c"), reference("missing")],
                ..ProjectFacts::default()
            },
        ),
        project(
            "c",
            ProjectFacts {
                references: vec![reference("a"), reference("c")],
                ..ProjectFacts::default()
            },
        ),
    ]);
    assert!(model.has_reference_cycle());
    assert_eq!(model.dependency_closure(0), [0, 1, 2]);
    assert_eq!(model.dependents(0), [2]);
    // A self-reference is dropped, an unknown one is kept unresolved.
    assert_eq!(model.edges.len(), 3);
    assert_eq!(model.unresolved_references, [(1, root().join("missing"))]);
    let acyclic = build(vec![
        project(
            "a",
            ProjectFacts {
                references: vec![reference("b")],
                ..ProjectFacts::default()
            },
        ),
        project("b", ProjectFacts::default()),
    ]);
    assert!(!acyclic.has_reference_cycle());
}

#[test]
fn references_to_project_files_pick_the_matching_project() {
    let mut a = project("lib", ProjectFacts::default());
    a.id = "t#lib/A.proj".into();
    a.targets.push(ProjectTarget {
        name: "A".into(),
        package: Some("A.proj".into()),
        ..ProjectTarget::default()
    });
    let mut b = project("lib", ProjectFacts::default());
    b.id = "t#lib/B.proj".into();
    b.targets.push(ProjectTarget {
        name: "B".into(),
        package: Some("B.proj".into()),
        ..ProjectTarget::default()
    });
    let app = project(
        "app",
        ProjectFacts {
            references: vec![reference("lib/B.proj")],
            ..ProjectFacts::default()
        },
    );
    let model = build(vec![a, b, app]);
    assert_eq!(model.edges.len(), 1);
    assert_eq!(model.projects[model.edges[0].to].id(), "t#lib/B.proj");
}

#[test]
fn groups_collect_their_projects_and_classify() {
    let group = ProjectGroup {
        kind: GroupKind::Solution,
        name: "All".into(),
        file: root().join("All.sln"),
    };
    let facts = |extra: &str| ProjectFacts {
        group: Some(group.clone()),
        metadata: vec![("build-system".into(), extra.into())],
        ..ProjectFacts::default()
    };
    let model = build(vec![
        project("a", facts("msbuild")),
        project("b", facts("msbuild")),
        project("c", ProjectFacts::default()),
    ]);
    assert_eq!(model.groups.len(), 1);
    assert_eq!(model.groups[0].projects, [0, 1]);
    assert_eq!(
        model.classification(0),
        [
            "project.t",
            "build-system.msbuild",
            "project.group.solution"
        ]
    );
    assert_eq!(model.classification(2), ["project.t"]);
}

#[test]
fn large_graphs_are_bounded_and_say_so() {
    let mut projects = Vec::new();
    for i in 0..(MAX_MODEL_PROJECTS + 10) {
        projects.push(project(&format!("p{i}"), ProjectFacts::default()));
    }
    let model = build(projects);
    assert_eq!(model.projects.len(), MAX_MODEL_PROJECTS);
    assert!(model.truncated);
    assert!(model.notes[0].contains("10 projects"), "{:?}", model.notes);
    // Lookups stay proportional to path depth.
    let file = root().join("p4000/a/b/c.t");
    assert_eq!(ids(&model, &file), ["t#p4000"]);

    // Every project referencing 256 others: edges are capped per project
    // by the contract, the closure still terminates.
    let mut projects = Vec::new();
    for i in 0..300 {
        let references = (0..300).map(|j| reference(&format!("q{j}"))).collect();
        projects.push(project(
            &format!("q{i}"),
            ProjectFacts {
                references,
                ..ProjectFacts::default()
            },
        ));
    }
    let model = build(projects);
    assert!(model.notes.iter().any(|n| n.contains("references beyond")));
    // References are capped at 256 per project (q0..q255, q0 itself among
    // them), so the closure reaches 256 projects.
    assert_eq!(
        model.dependency_closure(0).len(),
        ide_languages::project_model::MAX_REFERENCES
    );
}

#[test]
fn duplicate_ids_keep_the_first() {
    let model = build(vec![
        project("a", ProjectFacts::default()),
        project("a", ProjectFacts::default()),
    ]);
    assert_eq!(model.projects.len(), 1);
    assert!(model.notes[0].contains("twice"));
}

/// A folder that every project lists makes an edge for each pair of them.
#[test]
fn a_folder_shared_by_all_projects_stays_within_the_bound() {
    let projects: Vec<_> = (0..1000)
        .map(|i| {
            project(
                &format!("p{i}"),
                ProjectFacts {
                    source_sets: vec![
                        set(SourceSetKind::Main, &format!("p{i}/src")),
                        set(SourceSetKind::Main, "shared"),
                    ],
                    references: vec![reference(&format!("p{}", (i + 1) % 1000))],
                    ..ProjectFacts::default()
                },
            )
        })
        .collect();
    let model = build(projects);
    assert_eq!(model.edges.len(), MAX_MODEL_EDGES);
    assert!(model.truncated);
    // What the projects say of each other is not lost to it.
    let references = (model.edges.iter())
        .filter(|e| matches!(e.kind, EdgeKind::Reference(_)))
        .count();
    assert_eq!(references, 1000);
    assert_eq!(model.membership(&root().join("shared/a.t")).len(), 1000);
}

/// Advisory cost of a rebuild and of lookups at the model's bound
/// (`cargo test -p ide-core --features testing --release --lib
/// measure_model -- --ignored --nocapture`).
#[test]
#[ignore = "measurement"]
fn measure_model() {
    let projects: Vec<_> = (0..MAX_MODEL_PROJECTS)
        .map(|i| {
            project(
                &format!("g{}/p{i}", i % 64),
                ProjectFacts {
                    source_sets: vec![
                        set(SourceSetKind::Main, &format!("g{}/p{i}/src", i % 64)),
                        set(SourceSetKind::Test, &format!("g{}/p{i}/tests", i % 64)),
                    ],
                    references: vec![reference(&format!(
                        "g{}/p{}",
                        (i + 1) % 64,
                        (i + 1) % MAX_MODEL_PROJECTS
                    ))],
                    ..ProjectFacts::default()
                },
            )
        })
        .collect();
    let report = DiscoveryReport {
        projects,
        tasks: Vec::new(),
        failures: Vec::new(),
        truncated: false,
    };
    let started = std::time::Instant::now();
    let model = ProjectModel::build(&report, &[(RootId(1), root())]);
    let build = started.elapsed();
    let started = std::time::Instant::now();
    let mut hits = 0;
    for i in 0..10_000 {
        let p = i % MAX_MODEL_PROJECTS;
        hits += model
            .membership(&root().join(format!("g{}/p{p}/src/a/b/c.t", p % 64)))
            .len();
    }
    let lookups = started.elapsed();
    println!(
        "build {} projects, {} edges: {build:?}; 10,000 lookups: {lookups:?} ({hits} hits)",
        model.projects.len(),
        model.edges.len()
    );
}
