//! What is said about the difference between two schemas.

use ide_json_schema::compare::{Effect, compare};
use ide_json_schema::words::meaning;
use serde_json::{Value, json};

fn said(old: Value, new: Value) -> Vec<(Effect, String)> {
    let found = compare(&old, &new);
    assert!(!found.more);
    found
        .changes
        .into_iter()
        .map(|c| (c.effect, c.pointer))
        .collect()
}

fn one(old: Value, new: Value) -> Effect {
    let all = said(old, new);
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].0
}

#[test]
fn equal_schemas_do_not_differ() {
    let schema = json!({"type": "object", "properties": {"a": {"minimum": 1}}});
    assert!(said(schema.clone(), schema).is_empty());
    assert!(said(json!({"a": 1, "b": 2}), json!({"b": 2, "a": 1})).is_empty());
}

#[test]
fn a_keyword_says_whether_more_or_less_is_accepted() {
    use Effect::{Less, More, Note, Unclear};
    for (old, new, effect) in [
        (json!({"type": "integer"}), json!({"type": "number"}), More),
        (json!({"type": "number"}), json!({"type": "integer"}), Less),
        (
            json!({"type": "string"}),
            json!({"type": ["string", "null"]}),
            More,
        ),
        (json!({"type": "string"}), json!({"type": ["string"]}), Note),
        (json!({"type": "string"}), json!({"type": "array"}), Less),
        (json!({}), json!({"type": "array"}), Less),
        (json!({"minLength": 1}), json!({"minLength": 2}), Less),
        (json!({"maxItems": 1}), json!({"maxItems": 2}), More),
        (
            json!({"exclusiveMinimum": 3}),
            json!({"exclusiveMinimum": 2}),
            More,
        ),
        (json!({"maximum": 3}), json!({}), More),
        (json!({"multipleOf": 2}), json!({"multipleOf": 4}), Less),
        (json!({"multipleOf": 2}), json!({"multipleOf": 3}), Unclear),
        (json!({"pattern": "a"}), json!({"pattern": "b"}), Unclear),
        (
            json!({"uniqueItems": true}),
            json!({"uniqueItems": false}),
            More,
        ),
        (json!({"enum": [1, 2]}), json!({"enum": [2, 1, 3]}), More),
        (json!({"const": 1}), json!({"const": 2}), Less),
        (json!({"title": "a"}), json!({"title": "b"}), Note),
        (json!({"format": "date"}), json!({}), Note),
        (json!({"$ref": "#/a"}), json!({"$ref": "#/b"}), Unclear),
        (json!({"x-mine": 1}), json!({"x-mine": 2}), Note),
        (json!(true), json!(false), Less),
        (json!(false), json!({}), More),
        (
            json!({"anyOf": [{"const": 1}]}),
            json!({"anyOf": [{"const": 2}, {"const": 1}]}),
            More,
        ),
        (
            json!({"allOf": [{"const": 1}]}),
            json!({"allOf": [{"const": 1}, true]}),
            Less,
        ),
        (
            json!({"oneOf": [{"const": 1}]}),
            json!({"oneOf": [{"const": 1}, {"const": 2}]}),
            Unclear,
        ),
    ] {
        assert_eq!(one(old.clone(), new.clone()), effect, "{old} -> {new}");
    }
}

#[test]
fn members_depend_on_what_was_allowed_beside_them() {
    use Effect::{Less, More, Note, Unclear};
    let open = json!({"properties": {"a": {}}});
    let closed = json!({"properties": {"a": {}}, "additionalProperties": false});
    let with = |base: &Value, b: Value| {
        let mut schema = base.clone();
        schema["properties"]["b"] = b;
        schema
    };
    let (any, text) = (json!({}), json!({"type": "string"}));
    assert_eq!(one(open.clone(), with(&open, text.clone())), Less);
    assert_eq!(one(open.clone(), with(&open, any)), Note);
    assert_eq!(one(closed.clone(), with(&closed, text.clone())), More);
    assert_eq!(one(with(&closed, text.clone()), closed.clone()), Less);
    assert_eq!(one(with(&open, text.clone()), open.clone()), More);
    assert_eq!(one(open, closed.clone()), Less);
    let numbers = json!({"properties": {"a": {}}, "additionalProperties": {"type": "number"}});
    assert_eq!(one(numbers.clone(), with(&numbers, text)), Unclear);
    let needs = |names: Value| json!({"required": names});
    assert_eq!(
        said(needs(json!(["a", "b"])), needs(json!(["b", "c"]))),
        [
            (Less, "/required".to_owned()),
            (More, "/required".to_owned())
        ]
    );
}

#[test]
fn what_stands_under_not_and_if_counts_the_other_way_or_either_way() {
    let under = |word: &str, n: u32| json!({ word: {"maximum": n} });
    assert_eq!(one(under("not", 1), under("not", 2)), Effect::Less);
    assert_eq!(one(under("items", 1), under("items", 2)), Effect::More);
    assert_eq!(one(under("if", 1), under("if", 2)), Effect::Unclear);
    assert_eq!(one(under("then", 1), under("then", 2)), Effect::More);
    let twice = |n: u32| json!({"not": {"not": {"maximum": n}}});
    assert_eq!(one(twice(1), twice(2)), Effect::More);
    let one_of = |n: u32| json!({"oneOf": [{"maximum": n}, {"type": "string"}]});
    assert_eq!(one(one_of(1), one_of(2)), Effect::Unclear);
}

#[test]
fn places_are_json_pointers_and_gone_ones_are_of_the_old_schema() {
    let old = json!({"$defs": {"a/b": {"type": "string"}, "gone": {}}});
    let new = json!({"$defs": {"a/b": {"type": "number"}, "new": {}}});
    let found = compare(&old, &new).changes;
    let all: Vec<(&str, bool, Effect)> = (found.iter())
        .map(|c| (c.pointer.as_str(), c.gone, c.effect))
        .collect();
    assert_eq!(
        all,
        [
            ("/$defs/a~1b/type", false, Effect::Less),
            ("/$defs/gone", true, Effect::Unclear),
            ("/$defs/new", false, Effect::Note),
        ]
    );
    for c in &found {
        let schema = if c.gone { &old } else { &new };
        assert!(schema.pointer(&c.pointer).is_some(), "{}", c.pointer);
    }
}

#[test]
fn deep_and_very_different_schemas_end() {
    let deep = |last: u32| {
        let mut schema = json!({"maximum": last});
        for _ in 0..400 {
            schema = json!({"items": schema});
        }
        schema
    };
    let found = compare(&deep(1), &deep(2));
    assert_eq!(found.changes.len(), 1);
    assert_eq!(found.changes[0].effect, Effect::Unclear);
    let many = |from: u32| {
        let names = (from..from + 3000).map(|i| (format!("p{i}"), json!({"type": "string"})));
        json!({"properties": names.collect::<serde_json::Map<_, _>>()})
    };
    let found = compare(&many(0), &many(3000));
    assert!(found.more && found.changes.len() == 2000);
}

#[test]
fn each_keyword_has_a_meaning() {
    for word in [
        "type",
        "$dynamicRef",
        "unevaluatedItems",
        "id",
        "dependencies",
    ] {
        assert!(meaning(word).is_some(), "{word}");
    }
    assert_eq!(meaning("x-mine"), None);
}
