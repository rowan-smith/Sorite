use std::collections::HashSet;

use crate::convert::{Format, plain_number, write};
use crate::diff::{Lists, compare};
use crate::generate::{from_example, from_schema};
use crate::query::Query;
use crate::value::{Node, Value, place, same};

/// The tree of a JSON text, without places.
fn json(text: &str) -> Node {
    fn of(v: serde_json::Value) -> Node {
        use serde_json::Value as J;
        Node::new(match v {
            J::Null => Value::Null,
            J::Bool(b) => Value::Bool(b),
            J::Number(n) => Value::Number(n.to_string()),
            J::String(s) => Value::Text(s),
            J::Array(a) => Value::List(a.into_iter().map(of).collect()),
            J::Object(o) => Value::Map(o.into_iter().map(|(k, v)| (k, of(v))).collect()),
        })
    }
    of(serde_json::from_str(text).unwrap())
}

const STORE: &str = r#"{"store":{"book":[
 {"category":"reference","author":"Nigel Rees","title":"Sayings of the Century","price":8.95},
 {"category":"fiction","author":"Evelyn Waugh","title":"Sword of Honour","price":12.99},
 {"category":"fiction","author":"Herman Melville","title":"Moby Dick","isbn":"0-553-21311-3","price":8.99},
 {"category":"fiction","author":"J. R. R. Tolkien","title":"The Lord of the Rings","isbn":"0-395-19395-8","price":22.99}],
 "bicycle":{"color":"red","price":399}}}"#;

fn places(doc: &Node, query: &str) -> Vec<String> {
    let q = Query::parse(query).unwrap_or_else(|e| panic!("{query}: {e:?}"));
    let m = q.ask(doc, 1000, 100_000);
    assert!(!m.more);
    m.found.iter().map(|f| place(&f.steps)).collect()
}

#[test]
fn the_examples_of_the_standard() {
    let doc = json(STORE);
    let books = |of: &[usize], end: &str| -> Vec<String> {
        of.iter()
            .map(|i| format!("$.store.book[{i}]{end}"))
            .collect()
    };
    for (query, is) in [
        ("$.store.book[*].author", books(&[0, 1, 2, 3], ".author")),
        ("$..author", books(&[0, 1, 2, 3], ".author")),
        ("$..book[2]", books(&[2], "")),
        ("$..book[-1]", books(&[3], "")),
        ("$..book[0,1]", books(&[0, 1], "")),
        ("$..book[:2]", books(&[0, 1], "")),
        ("$..book[?@.isbn]", books(&[2, 3], "")),
        ("$..book[?@.price<10]", books(&[0, 2], "")),
        ("$..book[?!@.isbn && @.price > 10]", books(&[1], "")),
        (
            "$.store.book[?(@.price < 9 || @.author == 'Evelyn Waugh')].title",
            books(&[0, 1, 2], ".title"),
        ),
        ("$.store.book[?length(@.title) == 9]", books(&[2], "")),
        ("$.store.book[?count(@.*) > 4]", books(&[2, 3], "")),
        (
            "$.store.book[?@.price == value($..book[0].price)]",
            books(&[0], ""),
        ),
        (
            "$['store'][\"bicycle\"]['color']",
            vec!["$.store.bicycle.color".into()],
        ),
        ("$", vec!["$".into()]),
        ("$.nothing", vec![]),
    ] {
        assert_eq!(places(&doc, query), is, "{query}");
    }
    assert_eq!(places(&doc, "$.store.*").len(), 2);
    assert_eq!(places(&doc, "$..*").len(), 27);
}

#[test]
fn slices_and_comparisons_follow_the_standard() {
    let list = json(r#"["a","b","c","d","e","f","g"]"#);
    let at = |q: &str| places(&list, q).join(" ").replace('$', "");
    assert_eq!(at("$[1:3]"), "[1] [2]");
    assert_eq!(at("$[5:]"), "[5] [6]");
    assert_eq!(at("$[1:5:2]"), "[1] [3]");
    assert_eq!(at("$[5:1:-2]"), "[5] [3]");
    assert_eq!(at("$[::-1]"), "[6] [5] [4] [3] [2] [1] [0]");
    assert_eq!(at("$[::0]"), "");
    assert_eq!(at("$[-9223:9223]").split(' ').count(), 7);
    let doc = json(r#"{"o":{"x":1,"l":[1,2],"t":"b","n":null}}"#);
    for (test, holds) in [
        ("@.none == $.none", true),
        ("@.none == null", false),
        ("@.n == null", true),
        ("@.n", true),
        ("1 <= 1.0", true),
        ("@.t > 'a'", true),
        ("@.t > 1", false),
        ("@.l == @.l", true),
        ("@.x == 1e0", true),
        ("9007199254740993 == 9007199254740992", false),
        ("length(@.x) == @.none", true),
    ] {
        assert_eq!(
            places(&doc, &format!("$[?{test}]")).len(),
            usize::from(holds),
            "{test}"
        );
    }
}

#[test]
fn a_wrong_query_says_where() {
    for (query, at, what) in [
        ("store", 0, "begins with $"),
        ("$.", 2, "a name or *"),
        ("$['a", 4, "closing quote"),
        ("$[01]", 4, "whole number"),
        ("$.a b", 4, "not expected"),
        ("$[?@.a == ]", 10, "value to compare"),
        ("$[?@..a == 1]", 3, "several values"),
        ("$[?match(@.a, 'x')]", 3, "not supported"),
        ("$[?1]", 4, "comparison is missing"),
    ] {
        let e = Query::parse(query).unwrap_err();
        assert!(e.at == at && e.what.contains(what), "{query}: {e:?}");
    }
    let deep = format!("$[?{}@{}]", "(".repeat(5000), ")".repeat(5000));
    assert!(Query::parse(&deep).is_err());
    assert!(Query::parse(&format!("$[?{}@{}]", "(".repeat(500), ")".repeat(500))).is_err());
}

#[test]
fn a_query_stops_at_its_limits() {
    let doc = json(&format!("[{}0]", "0,".repeat(999)));
    let ask = |q: &str, most, work| {
        let m = Query::parse(q).unwrap().ask(&doc, most, work);
        (m.found.len(), m.more)
    };
    assert_eq!(ask("$[*]", 10, 10_000), (10, true));
    assert_eq!(ask("$[?count($[*]) == 1000]", 2000, 5000), (4, true));
}

#[test]
fn places_are_queries_for_themselves() {
    let doc = json(r#"{"a b":1,"it's":{"\n":2,"é":3,"$x":[4]},"":5}"#);
    for p in places(&doc, "$..*") {
        assert_eq!(places(&doc, &p), std::slice::from_ref(&p));
    }
}

const MIXED: &str = r#"{"title":"a: b","n":null,"on":"yes","num":"12","list":[1,null,[2,3]],"empty":{},"none":[],
 "tables":[{"x":1},{"x":2,"deep":{"y":"é\n"}}],"srv":{"a.b":{"k":true}},"big":18446744073709551615,"multi":"a\u0007"}"#;

#[test]
fn json_comes_back_as_it_was() {
    let doc = json(MIXED);
    let w = write(&doc, Format::Json).unwrap();
    assert!(w.lost.is_empty());
    assert!(same(&json(&w.text).value, &doc.value));
    assert_eq!(write(&json("[]"), Format::Json).unwrap().text, "[]\n");
}

#[test]
fn yaml_quotes_what_it_would_read_otherwise() {
    let w = write(&json(MIXED), Format::Yaml).unwrap();
    assert!(w.lost.is_empty());
    assert_eq!(
        w.text,
        "big: 18446744073709551615\nempty: {}\nlist:\n  - 1\n  - null\n  - - 2\n    - 3\nmulti: \"a\\u0007\"\n\"n\": null\nnone: []\nnum: \"12\"\n\"on\": \"yes\"\nsrv:\n  a.b:\n    k: true\ntables:\n  - x: 1\n  - deep:\n      \"y\": \"é\\n\"\n    x: 2\ntitle: \"a: b\"\n"
    );
}

#[test]
fn toml_says_what_it_leaves_out() {
    let w = write(&json(MIXED), Format::Toml).unwrap();
    assert_eq!(
        w.text,
        "big = \"18446744073709551615\"\nlist = [1, [2, 3]]\nmulti = \"a\\u0007\"\nnone = []\nnum = \"12\"\non = \"yes\"\ntitle = \"a: b\"\n\n[empty]\n\n[srv.\"a.b\"]\nk = true\n\n[[tables]]\nx = 1\n\n[[tables]]\nx = 2\n\n[tables.deep]\ny = \"é\\n\"\n"
    );
    let lost = w.lost.join("\n");
    assert!(lost.contains("$.n: TOML has no null"));
    assert!(lost.contains("$.list[1]: TOML has no null"));
    assert!(lost.contains("$.big: TOML's whole numbers"));
    assert!(
        write(&json("[1]"), Format::Toml)
            .unwrap_err()
            .contains("This is a list")
    );
}

#[test]
fn numbers_are_read_as_their_format_means_them() {
    for (text, is) in [
        ("0x1F", Some("31")),
        ("0o17", Some("15")),
        ("-0b11", Some("-3")),
        ("1_000", Some("1000")),
        ("+1", Some("1")),
        ("007", Some("7")),
        ("1.5e3", Some("1.5e3")),
        (".5", Some("0.5")),
        ("nan", None),
        ("-inf", None),
        (".inf", None),
    ] {
        assert_eq!(plain_number(text).as_deref(), is, "{text}");
    }
    let nan = Node::new(Value::List(vec![
        Node::number("nan"),
        Node::new(Value::DateTime("2026-01-01".into())),
    ]));
    let w = write(&nan, Format::Json).unwrap();
    assert!(w.text.contains("null") && w.lost.len() == 2);
}

fn changes(a: &str, b: &str, lists: Lists) -> Vec<String> {
    let (a, b) = (json(a), json(b));
    let found = compare(&a, &b, lists, 100);
    let sign = |c: &crate::diff::Change<'_>| match (c.old, c.new) {
        (Some(_), Some(_)) => '~',
        (Some(_), None) => '-',
        _ => '+',
    };
    found
        .changes
        .iter()
        .map(|c| format!("{}{}", sign(c), place(&c.at)))
        .collect()
}

#[test]
fn a_comparison_sees_values_and_not_their_writing() {
    let same = changes(
        r#"{"a":1,"b":[1,2]}"#,
        r#"{"b":[1.0,2],"a":1e0}"#,
        Lists::InOrder,
    );
    assert!(same.is_empty(), "{same:?}");
    assert_eq!(
        changes(
            r#"{"a":1,"b":2,"c":{"d":1}}"#,
            r#"{"a":1,"c":{"d":"1"},"e":null}"#,
            Lists::InOrder
        ),
        ["-$.b", "~$.c.d", "+$.e"]
    );
}

#[test]
fn items_of_lists_are_matched_as_asked() {
    let (a, b) = ("[1,2,3,4]", "[0,1,3,5]");
    assert_eq!(changes(a, b, Lists::InOrder), ["+$[0]", "-$[1]", "~$[3]"]);
    assert_eq!(changes(a, b, Lists::ByPlace), ["~$[0]", "~$[1]", "~$[3]"]);
    assert!(changes("[1,2,2]", "[2,1,2]", Lists::AsSets).is_empty());
    assert_eq!(changes("[1,2]", "[2,1,2]", Lists::AsSets), ["+$[2]"]);
    // An object is the same one by its id, and only what changed is named.
    let (a, b) = (
        r#"[{"id":1,"v":1},{"id":2,"v":2}]"#,
        r#"[{"id":3},{"id":1,"v":1},{"id":2,"v":9}]"#,
    );
    assert_eq!(changes(a, b, Lists::InOrder), ["+$[0]", "~$[2].v"]);
    assert_eq!(
        changes(a, r#"[{"id":7},{"id":2,"v":2}]"#, Lists::InOrder),
        ["-$[0]", "+$[0]"]
    );
}

const PERSON: &str = r##"{"type":"object","required":["id","email","tags","parent"],"properties":{
 "id":{"type":"string","format":"uuid"},"email":{"type":"string","format":"email"},"age":{"type":"integer","minimum":18,"maximum":20},
 "score":{"type":"number","minimum":-2,"maximum":2},"size":{"type":"integer","multipleOf":5,"minimum":1,"maximum":11},
 "tags":{"type":"array","items":{"enum":["a","b","c"]},"minItems":2,"maxItems":3,"uniqueItems":true},
 "parent":{"$ref":"#/$defs/maybe"},"code":{"type":"string","pattern":"^x$","maxLength":4}},"$defs":{"maybe":{"oneOf":[{"type":"null"},{"$ref":"#"}]}}}"##;

#[test]
fn made_data_keeps_to_its_schema_and_its_seed() {
    let schema = json(PERSON);
    let made = from_schema(&schema, 200, 7).unwrap();
    assert_eq!(made, from_schema(&schema, 200, 7).unwrap());
    assert_ne!(made, from_schema(&schema, 200, 8).unwrap());
    assert!(
        made.notes
            .iter()
            .any(|n| n.contains("\"pattern\" is not followed"))
    );
    let Value::List(people) = &made.node.value else {
        panic!()
    };
    assert_eq!(people.len(), 200);
    let number = |v: &Node| match &v.value {
        Value::Number(n) => n.parse::<f64>().unwrap(),
        other => panic!("{other:?}"),
    };
    let mut ids = HashSet::new();
    for p in people {
        let Value::Text(id) = &p.value.get("id").unwrap().value else {
            panic!()
        };
        assert!(id.len() == 36 && ids.insert(id.clone()));
        if let Some(age) = p.value.get("age") {
            assert!((18.0..=20.0).contains(&number(age)));
        }
        if let Some(score) = p.value.get("score") {
            assert!((-2.0..=2.0).contains(&number(score)));
        }
        if let Some(size) = p.value.get("size") {
            assert!([5.0, 10.0].contains(&number(size)));
        }
        let Value::List(tags) = &p.value.get("tags").unwrap().value else {
            panic!()
        };
        assert!((2..=3).contains(&tags.len()));
        assert!(!same(&tags[0].value, &tags[1].value));
        if let Some(code) = p.value.get("code") {
            assert!(matches!(&code.value, Value::Text(t) if t.chars().count() <= 4));
        }
    }
}

#[test]
fn data_like_an_example_has_its_names_and_kinds() {
    let example =
        json(r#"[{"id":1,"name":"x","when":"2024-01-02","price":1.50,"ok":true,"tags":["a"]}]"#);
    let made = from_example(&example, 3, 1).unwrap();
    let Value::List(items) = &made.node.value else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    for i in items {
        let Value::Map(m) = &i.value else { panic!() };
        let names: Vec<&str> = m.iter().map(|(k, _)| &**k).collect();
        assert_eq!(names.len(), 6);
        assert!(matches!(&i.value.get("when").unwrap().value, Value::Text(t) if t.len() == 10));
        assert!(
            matches!(&i.value.get("price").unwrap().value, Value::Number(n) if n.contains('.'))
        );
    }
    assert!(from_example(&example, 0, 1).is_err());
    // The first value for a seed is the same on every system.
    let one = write(
        &from_example(&json(r#"{"n":10,"city":"x"}"#), 1, 42)
            .unwrap()
            .node,
        Format::Json,
    );
    assert_eq!(
        one.unwrap().text,
        "{\n  \"city\": \"Perth\",\n  \"n\": 19\n}\n"
    );
}
