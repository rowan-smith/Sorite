use super::*;
use ide_language_api::markup::MarkupReader;

fn said(text: &str) -> Vec<String> {
    said_of("a.html", text)
}

fn said_of(rel: &str, text: &str) -> Vec<String> {
    let read = Html.read(rel, text).unwrap();
    let all = look(text, &read);
    (all.iter())
        .map(|f| {
            let sign = if f.sure { "" } else { "?" };
            let allowed = f
                .allowed
                .as_ref()
                .map_or(String::new(), |w| format!(" ({w})"));
            let line = text[..f.at.start].matches('\n').count() + 1;
            format!("{line}{sign} {}{allowed}", f.rule.id)
        })
        .collect()
}

#[test]
fn what_is_missing_is_found() {
    assert_eq!(
        said(
            "<img src=a.png>\n<img alt='' src=b><img alt='A cat'>\n<button><svg/></button>\n<a href=x><img src=c></a>\n<input>\n<h2> </h2>\n<iframe src=x></iframe>\n"
        ),
        [
            "1 image-alt",
            "3 button-name",
            "4 link-name",
            "4 image-alt",
            "5 field-label",
            "6 empty-heading",
            "7 frame-title",
        ]
    );
}

#[test]
fn what_is_given_is_taken() {
    let quiet = [
        "<label>Name <input></label><label for=a>Age</label><input id=a>",
        "<button aria-label='Close'><svg></svg></button><button title='Go'></button>",
        "<a href=x><img alt='Home' src=c></a><a>no link</a>",
        "<span id=n>Name</span><input aria-labelledby=n>",
        "<input type=submit><input type=hidden><input type=button value=Go>",
        "<div hidden><img></div><div style='display: none'><button></button></div>",
        "<div class=modal aria-hidden=true><button>Close</button></div>",
        "<div role='none'></div><p lang='pt-BR'>Oi</p>",
    ];
    for text in quiet {
        assert!(said(text).is_empty(), "{text}: {:?}", said(text));
    }
}

#[test]
fn what_is_not_known_is_not_said() {
    assert!(
        said("<img alt=\"{{ name }}\"><button>{{ text }}</button><a href=x><?= $a ?></a>")
            .is_empty()
    );
    let vue = "<script>let a = '<img>'</script>\n<template><div>\n<img :alt=\"x\"><img v-bind=\"all\"><Icon/>\n<button><Icon /></button><button v-html=\"y\"></button>\n<img src=\"a\"></div></template>\n<style>a{}</style>";
    assert_eq!(said_of("A.vue", vue), ["5 image-alt"]);
    // The outermost element gets what is written on the component.
    let outermost = "<template><button><i></i></button></template>";
    assert_eq!(said_of("B.vue", outermost), ["1? button-name"]);
    let svelte = "<img {alt} src=\"a\"><img {...all}><button on:click={() => { go({}) }}>{text}</button>\n<div on:click={go}>A</div>\n{#if a}<img src={a}>{/if}";
    assert_eq!(
        said_of("A.svelte", svelte),
        ["2? click-only", "3 image-alt"]
    );
    // A label can be where a component puts it.
    assert!(said("<my-field><input></my-field>").is_empty());
    assert_eq!(said("<input id=a>"), ["1? field-label"]);
}

#[test]
fn a_page_is_looked_at_as_a_whole() {
    let text = "<!doctype html>\n<html><head>\n<meta name=viewport content='width=device-width, user-scalable=no'>\n</head><body>\n<h1>A</h1><h3>B</h3>\n<label for=no>C</label>\n<i id=x></i><p id=x aria-describedby=x>D</p>\n</body></html>";
    assert_eq!(
        said(text),
        [
            "2 page-language",
            "2 page-title",
            "3 page-zoom",
            "5? heading-order",
            "6? missing-id",
            "7? duplicate-id",
        ]
    );
    assert!(said("<html lang=en><head><title>A</title></head></html>").is_empty());
}

#[test]
fn roles_and_attributes_are_those_that_there_are() {
    assert_eq!(
        said(
            "<p role=buton></p>\n<p aria-lable=x aria-hidden=yes></p>\n<p role=checkbox aria-label=a></p>\n<input type=checkbox role=switch aria-label=a>\n<p tabindex=3></p><div aria-hidden=true><a href=x>A</a></div>"
        ),
        [
            "1 aria-role",
            "2 aria-attribute",
            "2 aria-value",
            "3 aria-needed",
            "5? tab-order",
            "5 hidden-focus",
        ]
    );
    let text = "<p aria-lable=x>A</p>";
    let found = look(text, &Html.read("a.html", text).unwrap());
    assert_eq!(
        found[0].message,
        "There is no aria-lable. Is it aria-label?"
    );
    assert_eq!(found[0].fixes[0].with, "aria-label");
    assert_eq!(&text[found[0].fixes[0].at.clone()], "aria-lable");
}

#[test]
fn contrast_is_said_only_of_colours_that_are_known() {
    assert_eq!(
        said(
            "<p style='color: #ccc; background: #fff'>A</p>\n<p style='color: #777; background: white; font-size: 12px'>A</p>\n<p style='color: #777; background: white; font-size: 30px'>A</p>\n<p style='color: #777'>A</p><p style='color: var(--x); background: #fff'>A</p>\n<div style='background: #fff'><p style='color: #ccc'>A</p></div>"
        ),
        ["1 contrast", "2 contrast", "5? contrast"]
    );
}

#[test]
fn a_comment_allows_with_a_reason_only() {
    let text = "<!-- a11y-ignore image-alt: The text beside it says it -->\n<img>\n<!-- a11y-ignore image-alt -->\n<img>\n<!-- a11y-ignore link-name: no -->\n<img>";
    assert_eq!(
        said(text),
        [
            "2 image-alt (The text beside it says it)",
            "4 image-alt",
            "6 image-alt",
        ]
    );
}

#[test]
fn a_reason_is_written_where_it_counts() {
    for text in [
        "<p>\n  <img src=a>\n</p>",
        "<p>A <img></p>",
        "<!-- a11y-ignore contrast: x -->\n<!-- y --><img>",
    ] {
        let read = Html.read("a.html", text).unwrap();
        let found = look(text, &read);
        assert!(found[0].allowed.is_none());
        let said = allowance(found[0].rule, " The text says it ").unwrap();
        let (at, comment) = Html.comment(text, &read.elements[found[0].element], &said);
        let mut text = text.to_owned();
        text.insert_str(at, &comment);
        let now = look(&text, &Html.read("a.html", &text).unwrap());
        assert_eq!(now.len(), 1, "{text}");
        assert_eq!(
            now[0].allowed.as_deref(),
            Some("The text says it"),
            "{text}"
        );
    }
    assert!(allowance(&IMAGE, " ").is_err());
    assert!(allowance(&IMAGE, "a --> b").is_err());
}

/// Problems link to the part of the guide with this name.
#[test]
fn the_guide_has_every_rule() {
    let guide = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/docs/guides/accessibility-lens.md"
    );
    let guide = std::fs::read_to_string(guide).unwrap();
    for rule in RULES {
        let heading = format!("### {} {{#{}}}", rule.title, rule.id);
        assert!(guide.contains(&heading), "{heading}");
    }
}

/// Broken and hostile files end, and every place is in the text.
#[test]
fn any_text_is_read() {
    let parts = [
        "<",
        ">",
        "a",
        " ",
        "=",
        "'",
        "\"",
        "/",
        "{",
        "}",
        "{{",
        "<!--",
        "-->",
        "é",
        "<img",
        "</p>",
        "<p ",
        "<svg/>",
        "<?",
        "<%",
        "<textarea>",
        "&amp;",
        "\n",
        "role=",
    ];
    let mut n = 7u64;
    for _ in 0..3000 {
        let mut text = String::new();
        for _ in 0..24 {
            n = n
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text += parts[(n >> 33) as usize % parts.len()];
        }
        for rel in ["a.html", "a.vue", "a.svelte"] {
            let read = Html.read(rel, &text).unwrap();
            for f in look(&text, &read) {
                assert!(text.get(f.at.clone()).is_some(), "{text}");
            }
        }
    }
    let deep = "<div>".repeat(5000) + "<img>";
    let read = Html.read("a.html", &deep).unwrap();
    assert!(!read.complete);
    assert_eq!(look(&deep, &read).len(), 1);
}

/// Compare with the test pages that the W3C publishes, when a folder with
/// them is named. They are not a part of Sorite.
#[test]
fn published_cases() {
    let Ok(folder) = std::env::var("ACT_CASES") else {
        return;
    };
    let index = std::fs::read_to_string(format!("{folder}/index.tsv")).unwrap();
    for line in index.lines() {
        let [file, rule, expected, title] = line.split('\t').collect::<Vec<_>>()[..] else {
            continue;
        };
        let text = std::fs::read_to_string(format!("{folder}/{file}")).unwrap();
        let read = Html.read(&format!("{file}.html"), &text).unwrap();
        let found = look(&text, &read);
        let all: Vec<String> = (found.iter())
            .map(|f| {
                format!(
                    "{}{}",
                    f.rule.act.unwrap_or(f.rule.id),
                    if f.sure { "" } else { "?" }
                )
            })
            .collect();
        println!(
            "CASE\t{rule}\t{expected}\t{title}\t{file}\t{}",
            all.join(" ")
        );
    }
}
