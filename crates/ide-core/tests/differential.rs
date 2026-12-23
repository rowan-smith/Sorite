//! The differential verification harness, and the part of its C# slice
//! that needs no server: what Sorite's own analysis says about the
//! reviewed fixture `extensions/languages/dotnet/tests/fixtures/
//! intelligence`. `intelligence_real.rs` adds the compiler-backed
//! providers.

use ide_core::contracts::Confidence;

#[path = "tests_support/csharp.rs"]
mod csharp;
#[path = "tests_support/differential.rs"]
mod differential;

use differential::*;

fn item(byte: usize, name: &str, values: &[(&'static str, &str)]) -> Item {
    Item {
        key: Key {
            path: "A".into(),
            byte,
            name: name.into(),
        },
        values: values.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
    }
}

fn context(build: &str) -> Context {
    Context {
        text: "t".into(),
        build: build.into(),
    }
}

fn seen(native: bool, confidence: Confidence, items: Vec<Item>) -> Observation {
    Observation {
        provider: if native { "native 1" } else { "server 1" }.into(),
        native,
        confidence,
        context: context("a"),
        answer: Answer::Items {
            items,
            partial: None,
        },
    }
}

#[test]
fn findings_are_classified_by_what_was_claimed() {
    let expected = [
        item(1, "x", &[("kind", "class"), ("type", "int")]),
        item(9, "y", &[("kind", "field")]),
    ];
    let judge_one = |o: &Observation| judge(&expected, &context("a"), o, &[], &[]);
    // Approximate: a gap is incompleteness, a wrong statement a defect, and
    // what it leaves unsaid is counted, not guessed.
    let v = judge_one(&seen(
        true,
        Confidence::Approximate,
        vec![item(1, "x", &[("kind", "struct")])],
    ));
    assert_eq!((v.given, v.right), (1, 0));
    assert_eq!(v.count(Class::Incomplete), 1);
    assert_eq!(v.count(Class::NativeDefect), 1);
    assert_eq!(v.unstated["type"], 1);
    // Authoritative: a gap is a defect.
    let v = judge_one(&seen(false, Confidence::Authoritative, vec![]));
    assert_eq!(v.count(Class::ReferenceDefect), 2);
    // An extra or repeated fact is one too.
    let v = judge_one(&seen(
        false,
        Confidence::Authoritative,
        vec![
            expected[0].clone(),
            expected[0].clone(),
            expected[1].clone(),
            item(20, "z", &[]),
        ],
    ));
    assert_eq!((v.right, v.count(Class::ReferenceDefect)), (2, 2));
}

#[test]
fn answers_that_cannot_be_compared_are_not() {
    let expected = [item(1, "x", &[])];
    let mut o = seen(false, Confidence::Authoritative, vec![]);
    o.context = context("b");
    let v = judge(&expected, &context("a"), &o, &[], &[]);
    assert_eq!(v.count(Class::Mismatched), 1);
    assert_eq!(v.findings.len(), 1);
    o.answer = Answer::Unsupported("no such request".into());
    let v = judge(&expected, &context("a"), &o, &[], &[]);
    assert_eq!(v.count(Class::Unsupported), 1);
    o.answer = Answer::Failed("timed out".into());
    let v = judge(&expected, &context("a"), &o, &[], &[]);
    assert_eq!(v.count(Class::ReferenceDefect), 1);
}

#[test]
fn equivalence_is_by_named_rule_and_accepted_differences_stay_visible() {
    let expected = [item(1, "x", &[("kind", "class")])];
    let o = seen(
        false,
        Confidence::Authoritative,
        vec![item(1, "x", &[("kind", "record")])],
    );
    let rule = Rule {
        field: "kind",
        same: |want, got| want == "class" && got == "record",
        why: "a record is a class",
    };
    let v = judge(&expected, &context("a"), &o, &[rule], &[]);
    assert_eq!((v.right, v.findings.len()), (1, 0));
    let accepted = Accepted {
        provider: "server",
        name: "x",
        what: "kind",
        why: "reviewed",
    };
    let v = judge(&expected, &context("a"), &o, &[], &[accepted]);
    assert_eq!((v.right, v.count(Class::ProviderDifference)), (0, 1));
}

#[test]
fn a_majority_decides_nothing() {
    let same = || {
        seen(
            false,
            Confidence::Authoritative,
            vec![item(1, "x", &[("type", "int")])],
        )
    };
    let other = seen(
        true,
        Confidence::Approximate,
        vec![item(1, "x", &[("type", "long")])],
    );
    let found = disagreements(&[same(), same(), other]);
    assert_eq!(found.len(), 4, "each pair, each side: {found:?}");
    assert!(found.iter().all(|f| f.class == Class::Unresolved));
}

#[test]
fn places_are_bytes_of_the_utf8_text() {
    let text = "a\n😀é x\n";
    assert_eq!(byte_at(text, 1, 4), text.find('x').unwrap());
    assert_eq!(byte_at(text, 1, 2), text.find('é').unwrap());
    assert_eq!(byte_at(text, 9, 0), text.len());
}

/// What the native analysis may get wrong, each with its reason. Anything
/// else is a regression.
#[test]
fn native_csharp_facts_match_the_reviewed_fixture() {
    let mut out = String::new();
    let mut unknown = Vec::new();
    let mut known = Vec::new();
    for capability in [csharp::DECLARATIONS, csharp::QUERIES] {
        let mut verdicts = Vec::new();
        for file in csharp::files(capability) {
            let text = csharp::fixture_text(file);
            let expected = csharp::expected(capability, file, &text, "net10.0");
            let seen = csharp::native(capability, file, &text, "net10.0");
            let v = judge(
                &expected,
                &seen.context.clone(),
                &seen,
                csharp::rules(capability),
                csharp::accepted(capability),
            );
            for f in &v.findings {
                if f.class == Class::NativeDefect
                    && !csharp::KNOWN_NATIVE
                        .iter()
                        .any(|(name, _)| f.detail.contains(name))
                {
                    unknown.push(f.clone());
                }
            }
            verdicts.push(v);
        }
        // A listed fault that is gone must leave the list.
        for (name, why) in csharp::KNOWN_NATIVE {
            known.extend(
                verdicts
                    .iter()
                    .flat_map(|v| &v.findings)
                    .any(|f| f.detail.contains(name))
                    .then_some(*why),
            );
        }
        out.push_str(&report(capability, &verdicts));
    }
    println!("{out}");
    assert!(unknown.is_empty(), "{unknown:#?}");
    assert_eq!(known.len(), csharp::KNOWN_NATIVE.len(), "seen: {known:?}");
}

/// A document edited and repaired answers as one read afresh.
#[test]
fn native_facts_after_edits_equal_a_fresh_reading() {
    for file in ["App/Shapes.cs", "App/Queries.cs"] {
        let text = csharp::fixture_text(file);
        csharp::incremental_equals_fresh(&text);
    }
}
