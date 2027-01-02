//! Sorite's schema checks against the cases of those who wrote the
//! standards. The cases are not in this repository. Get them, then:
//!
//! ```text
//! SORITE_SCHEMA_CASES=FOLDER cargo test -p ide-schemas --test standards -- --ignored --nocapture
//! ```
//!
//! FOLDER has `suite` (json-schema-org/JSON-Schema-Test-Suite), and
//! `oas-3.1` and `oas-3.2` (`tests/schema` of OAI/OpenAPI-Specification on
//! its branches `v3.1-dev` and `v3.2-dev`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_languages::structured::schema::{Dialect, SchemaDoc, SchemaLimits, SchemaSet, validate};
use ide_languages::structured::{Format, Limits, analyze};
use ide_schemas::bundled::{companions, find};
use serde_json::Value;

fn bundled(id: &str) -> SchemaSet {
    let b = find(id).unwrap();
    let root = b.value();
    SchemaSet {
        others: companions(b.base_url(), &root),
        main: SchemaDoc {
            id: b.base_url().to_owned(),
            root,
        },
    }
}

/// What is wrong, by code and message.
fn problems(format: Format, text: &str, set: &SchemaSet) -> Vec<(&'static str, String)> {
    let a = analyze(format, text, Limits::default());
    let found = validate(&a, set, SchemaLimits::default());
    found.into_iter().map(|p| (p.code, p.message)).collect()
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    let mut all: Vec<_> = entries.map(|e| e.unwrap().path()).collect();
    all.sort();
    all.retain(|p| p.is_file());
    all
}

fn cases() -> PathBuf {
    PathBuf::from(std::env::var_os("SORITE_SCHEMA_CASES").expect("SORITE_SCHEMA_CASES"))
}

/// Cases of rules that are newer than the published schemas. Another
/// validator accepts them with these schemas too.
const NOT_PUBLISHED: [&str; 4] = [
    "header-object-name.yaml",
    "media-type-description.yaml",
    "parameter-object-header-name.yaml",
    "parameter-object-path-required-content.yaml",
];

#[test]
#[ignore = "needs the cases of the OpenAPI Initiative"]
fn openapi_documents_are_judged_as_their_authors_do() {
    let mut wrong = Vec::new();
    for version in ["3.1", "3.2"] {
        let set = bundled(&format!("openapi-{version}"));
        for (folder, good) in [("pass", true), ("fail", false)] {
            let all = files(&cases().join(format!("oas-{version}")).join(folder));
            assert!(all.len() > 10);
            for file in &all {
                let mut found = problems(Format::Yaml, &fs::read_to_string(file).unwrap(), &set);
                found.retain(|(code, _)| *code != "deprecated");
                let name = file.file_name().unwrap().to_string_lossy();
                let newer = version == "3.2" && !good && NOT_PUBLISHED.contains(&&*name);
                if found.is_empty() != (good || newer) {
                    wrong.push(format!("{version} {folder}/{name}: {found:?}"));
                }
            }
            println!("{version} {folder}: {} documents", all.len());
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `3`: from draft 3 on, `<=7`: up to draft 7, `=2019`: only that one.
fn is_for(year: u32, drafts: &str) -> bool {
    drafts.split(',').all(|part| {
        let number: u32 = part.trim_start_matches(['<', '=']).parse().unwrap_or(0);
        match part {
            _ if part.starts_with("<=") => year <= number,
            _ if part.starts_with('=') => year == number,
            _ => year >= number,
        }
    })
}

/// Files of the suite whose cases Sorite does not follow, and why. Each
/// other case of each draft must be judged as the suite does.
const NOT_FOLLOWED: [(&str, &str); 1] = [(
    "vocabulary",
    "a meta-schema of one's own cannot switch keywords off",
)];

#[test]
#[ignore = "needs the JSON Schema Test Suite"]
fn json_schema_cases() {
    let mut wrong_at_all = Vec::new();
    for dialect in Dialect::ALL {
        let year = match dialect {
            Dialect::Draft4 => 4,
            Dialect::Draft6 => 6,
            Dialect::Draft7 => 7,
            Dialect::Draft2019 => 2019,
            Dialect::Draft2020 => 2020,
        };
        let (mut all, mut wrong) = (0, 0);
        for file in files(&cases().join("suite/validation/tests")) {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let mut bad = Vec::new();
            let groups: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            for group in groups["tests"].as_array().unwrap() {
                if !(group["compatibility"].as_str()).is_none_or(|c| is_for(year, c)) {
                    continue;
                }
                // The suite says the draft beside the schema, Sorite reads
                // it in the schema.
                let mut schema = group["schema"].clone();
                if let Some(map) = schema.as_object_mut()
                    && !map.contains_key("$schema")
                {
                    map.insert("$schema".into(), dialect.uri().into());
                }
                let root = Arc::new(schema);
                let mut set = SchemaSet {
                    others: companions("", &root),
                    main: SchemaDoc {
                        id: String::new(),
                        root,
                    },
                };
                for (uri, schema) in group["externalSchemas"].as_object().into_iter().flatten() {
                    let mut schema = schema.clone();
                    if let Some(map) = schema.as_object_mut()
                        && !map.contains_key("$schema")
                    {
                        map.insert("$schema".into(), dialect.uri().into());
                    }
                    set.others.push(SchemaDoc {
                        id: uri.clone(),
                        root: Arc::new(schema),
                    });
                }
                for test in group["tests"].as_array().unwrap() {
                    if !(test["compatibility"].as_str()).is_none_or(|c| is_for(year, c)) {
                        continue;
                    }
                    all += 1;
                    let text = test["data"].to_string();
                    let found = problems(Format::Json, &text, &set);
                    let valid = found.iter().all(|(code, _)| *code == "deprecated");
                    if Some(valid) != test["valid"].as_bool() {
                        bad.push(format!(
                            "  {name}: {}: {}",
                            group["description"], test["description"]
                        ));
                    }
                }
            }
            wrong += bad.len();
            if !name.starts_with("format-") && NOT_FOLLOWED.iter().all(|(f, _)| *f != name) {
                wrong_at_all.extend(bad.into_iter().map(|b| format!("{}{b}", dialect.called())));
            }
        }
        println!("{}: {} of {all}", dialect.called(), all - wrong);
    }
    assert!(wrong_at_all.is_empty(), "{}", wrong_at_all.join("\n"));
}

#[test]
#[ignore = "a measurement: give it an OpenAPI document in SORITE_OPENAPI_DOCUMENT"]
fn what_a_document_costs() {
    let file = std::env::var_os("SORITE_OPENAPI_DOCUMENT").expect("SORITE_OPENAPI_DOCUMENT");
    let text = fs::read_to_string(file).unwrap();
    let id = match text.contains("\"openapi\": \"3.0") {
        true => "openapi-3.0",
        false => "openapi-3.1",
    };
    let set = bundled(id);
    let start = std::time::Instant::now();
    let a = analyze(Format::Json, &text, Limits::default());
    println!(
        "{} KiB, {} values, read in {:?}",
        text.len() / 1024,
        a.nodes.len(),
        start.elapsed()
    );
    for limits in [
        SchemaLimits::default(),
        SchemaLimits {
            max_steps: usize::MAX,
            max_time: std::time::Duration::from_secs(600),
            ..SchemaLimits::default()
        },
    ] {
        let start = std::time::Instant::now();
        let found = validate(&a, &set, limits);
        let last = found.last().map(|p| (p.code, p.message.clone()));
        println!(
            "{id}: {} problems in {:?}; {last:?}",
            found.len(),
            start.elapsed()
        );
    }
}
