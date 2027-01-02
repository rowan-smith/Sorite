use super::names::{Names, words};
use super::*;

fn defined(text: &str, d: Dialect) -> Vec<String> {
    let s = read(text, d);
    (s.defined.iter())
        .map(|v| {
            assert_eq!(&text[v.at.clone()], v.name);
            let scope = &s.scopes[v.scope];
            format!(
                "{} = {} in [{}]{}",
                v.name,
                v.value,
                scope.selector,
                scope
                    .conditions
                    .iter()
                    .map(|c| format!(" {c}"))
                    .collect::<String>()
            )
        })
        .collect()
}

fn reads(text: &str, d: Dialect) -> Vec<String> {
    let s = read(text, d);
    (s.reads.iter())
        .map(|r| {
            let module = r
                .module
                .as_ref()
                .map(|m| format!("{m}."))
                .unwrap_or_default();
            let fallback = r
                .fallback
                .as_ref()
                .map(|f| format!(" or {f}"))
                .unwrap_or_default();
            format!("{}: {module}{}{fallback}", r.within, r.name)
        })
        .collect()
}

fn classes(text: &str, d: Dialect) -> Vec<String> {
    let s = read(text, d);
    (s.classes.iter())
        .map(|c| {
            let more = if c.begins { "…" } else { "" };
            if !c.joined && !c.name.contains(':') {
                assert_eq!(&text[c.at.clone()], format!(".{}", c.name));
            }
            format!("{}{more} in {}", c.name, s.scopes[c.scope].selector)
        })
        .collect()
}

#[test]
fn variables_have_their_rule_and_conditions() {
    let text = r#"
/* --no: 1; */
:root { --brand: #3b82f6; --empty:; --json: { "a": 1; }; }
@media (prefers-color-scheme: dark) { :root, .dark { --brand: var(--blue, #11f); } }
@property --angle { syntax: "<angle>"; inherits: false; initial-value: 0deg }
@theme { --color-tea: green }
"#;
    assert_eq!(
        defined(text, Dialect::Css),
        [
            "--brand = #3b82f6 in [:root]",
            "--empty =  in [:root]",
            "--json = { \"a\": 1; } in [:root]",
            "--brand = var(--blue, #11f) in [:root, .dark] @media (prefers-color-scheme: dark)",
            "--angle = 0deg in []",
            "--color-tea = green in []",
        ]
    );
    let s = read(text, Dialect::Css);
    assert_eq!(
        (s.defined[4].made, s.defined[5].made),
        (Made::Registered, Made::Theme)
    );
    assert_eq!(s.conditions.len(), 1);
    assert!(s.broken.is_none());
}

#[test]
fn what_reads_a_variable_is_known() {
    let css = ".a { width: calc(var( --w ) * 2 + var(--x, var(--y, 1px))); transition: --w 1s; anchor-name: --z; content: \"var(--no)\"; }\n@container style(--wide: 1) { b { color: red } }";
    assert_eq!(
        reads(css, Dialect::Css),
        [
            "width: --w",
            "width: --x or var(--y, 1px)",
            "width: --y or 1px",
            "transition: --w",
            "@container: --wide"
        ]
    );
    let scss = "$a: 1px !default; // $no\n.b { margin: -$a palette.$tea; width: calc(100% - #{$w}); @include box($size: $a); content: \"#{$t}\"; }\n@if $dark { }";
    assert_eq!(
        reads(scss, Dialect::Scss),
        [
            "margin: $a",
            "margin: palette.$tea",
            "width: $w",
            "@include: $a",
            "content: $t",
            "@if: $dark"
        ]
    );
    assert_eq!(read(scss, Dialect::Scss).defined[0].made, Made::Default);
    let less =
        "@a: 1px;\n.b { margin: @a; .mix(@c); width: ~\"@{w}px\"; @media @phone { color: @@d } }";
    assert_eq!(defined(less, Dialect::Less), ["@a = 1px in []"]);
    assert_eq!(
        reads(less, Dialect::Less),
        [
            "margin: @a",
            "a mixin call: @c",
            "width: @w",
            "@media: @phone",
            "color: @d"
        ]
    );
}

#[test]
fn what_holds_in_a_part_only_is_known() {
    let scss = "@mixin box($a, $b: $c, $d...) { x: $a }\n@each $k, $v in $map { x: $k }";
    let s = read(scss, Dialect::Scss);
    let all: Vec<&str> = s.arguments.iter().map(String::as_str).collect();
    assert_eq!(all, ["$a", "$b", "$d", "$k", "$v"]);
    let s = read(".m(@a; @b: 1) when (@c) { x: @a }", Dialect::Less);
    assert!(s.arguments.contains("@a") && s.arguments.contains("@b"));
}

#[test]
fn classes_are_read_from_nested_selectors() {
    let css =
        ".card, a.link:not(.off, [title=\".no\"]) > .b\\:c { .in & { top: 0 } &.on { top: .5px } }";
    assert_eq!(
        classes(css, Dialect::Css),
        [
            "card in .card, a.link:not(.off, [title=\".no\"]) > .b\\:c",
            "link in .card, a.link:not(.off, [title=\".no\"]) > .b\\:c",
            "off in .card, a.link:not(.off, [title=\".no\"]) > .b\\:c",
            "b:c in .card, a.link:not(.off, [title=\".no\"]) > .b\\:c",
            "in in .in .card, .in a.link:not(.off, [title=\".no\"]) > .b\\:c",
            "on in .card.on, a.link:not(.off, [title=\".no\"]) > .b\\:c.on",
        ]
    );
    let scss = ".menu { &-item { &__icon { top: 0 } &:hover { top: 0 } } .sub { top: 0 } }\n@for $i from 1 through 3 { .m-#{$i} { top: 0 } }";
    assert_eq!(
        classes(scss, Dialect::Scss),
        [
            "menu in .menu",
            "menu-item in .menu-item",
            "menu-item__icon in .menu-item__icon",
            "sub in .menu .sub",
            "m-… in .m-#{$i}",
        ]
    );
    // Steps of an animation and numbers are no classes.
    assert!(
        classes(
            "@keyframes x { 0.5% { top: 0 } from { top: 0 } }",
            Dialect::Css
        )
        .is_empty()
    );
}

#[test]
fn imports_layers_and_what_is_taken() {
    let css = "@import url(\"a.css\") layer(base) screen;\n@import url(b.css);\n@import 'c.css';\n@layer reset, base;\n@layer base { .x { @apply flex md:p-2; composes: y z; } .q { composes: a from './b.css' } }";
    let s = read(css, Dialect::Css);
    let all: Vec<_> = s
        .imports
        .iter()
        .map(|i| (i.target.as_str(), i.with.as_str()))
        .collect();
    assert_eq!(
        all,
        [
            ("a.css", "layer(base) screen"),
            ("b.css", ""),
            ("c.css", "")
        ]
    );
    let layers: Vec<&str> = s.layers.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(layers, ["reset", "base", "base"]);
    assert!(s.layers.iter().all(|(l, at)| &css[at.clone()] == l));
    let taken: Vec<_> = s.taken.iter().map(|t| (t.name.as_str(), t.by)).collect();
    assert_eq!(
        taken,
        [
            ("flex", "@apply"),
            ("md:p-2", "@apply"),
            ("y", "composes"),
            ("z", "composes")
        ]
    );
    let scss = "@use 'sass:map';\n@use \"palette\" as p with ($a: \"b\");\n@forward 'x' show y;\n@import 'one', 'two';\n.a { @extend .b; }";
    let s = read(scss, Dialect::Scss);
    let all: Vec<_> = (s.imports.iter())
        .map(|i| format!("{} {} {}", i.kind, i.target, i.with))
        .collect();
    assert_eq!(
        all,
        [
            "use sass:map ",
            "use palette as p with ($a: \"b\")",
            "forward x show y",
            "import one ",
            "import two "
        ]
    );
    assert_eq!(s.taken[0].name, "b");
}

#[test]
fn broken_and_deep_sheets_are_survived() {
    for d in [Dialect::Css, Dialect::Scss, Dialect::Less] {
        for text in [
            "",
            "}",
            "}}}a{",
            "a{",
            "a{b:c",
            ":",
            "@",
            "@;",
            "--:;",
            ".",
            ".a{&",
            "\"",
            "url(",
            "/*",
            "a{b:url(x",
            "é{--é:var(--é",
            "@media{",
            "#{",
            "a{--x:{",
            "\\",
            "@layer",
            "@import",
            "@property{}",
            "@import url(",
            ".a{&-#{",
            "var(--",
            "$",
            "@{",
            "a\\",
            "@use 'x",
        ] {
            read(text, d);
            blocks(text);
            super::names::read(text);
        }
        let s = read(&"a{".repeat(100_000), d);
        assert!(s.broken.is_some());
    }
    assert!(
        read("a { top: 0 } } b { --x: 1 }", Dialect::Css)
            .broken
            .is_some()
    );
    assert_eq!(
        read("a { top: 0 } } b { --x: 1 }", Dialect::Css)
            .defined
            .len(),
        1
    );
}

#[test]
fn style_blocks_of_components_are_found() {
    let text = "<template><p class=\"a\"/></template>\n<style lang=\"scss\" scoped>$a: 1;</style>\n<style>b{}</style><style lang=\"stylus\">x</style>";
    let all: Vec<_> = (blocks(text).into_iter())
        .map(|(at, d, s)| (&text[at], d, s))
        .collect();
    assert_eq!(
        all,
        [
            ("$a: 1;", Dialect::Scss, true),
            ("b{}", Dialect::Css, false)
        ]
    );
}

fn said(text: &str, n: &Names) -> Vec<String> {
    (n.classes.iter())
        .map(|c| {
            assert_eq!(text[c.at.clone()].replace('\\', ""), c.name);
            format!("{}{}", c.name, if c.begins { "…" } else { "" })
        })
        .collect()
}

#[test]
fn pages_and_code_name_classes() {
    let of = |text: &str| said(text, &names::read(text));
    assert_eq!(
        of("<p class=\"card  md:flex\" id=\"no\"><b class=one>"),
        ["card", "md:flex", "one"]
    );
    assert_eq!(
        of(
            "<A className={clsx('a', x === 'no' && \"b\", { c: on, 'd-e': off }, `f g-${n} ${m ? 'h' : ''}-z`)} activeClassName='i'/>"
        ),
        ["a", "b", "c", "d-e", "f", "g-…", "h", "i"]
    );
    assert_eq!(
        of(
            "<p :class=\"[open ? 'x' : 'y', { z: a }]\"/><p class:on={a} class:list={['l']}/><p [class.off]=\"b\" [ngClass]=\"{'n': c}\">"
        ),
        ["x", "y", "z", "on", "l", "off", "n"]
    );
    assert_eq!(
        of(
            "el.classList.add('s', 't'); document.querySelector('.u > a.v'); const c = 'btn-' + size; el.className = 'w-' + n; f({ className: 'k' });"
        ),
        ["s", "t", "u", "v", "w-…", "k"]
    );
    assert_eq!(
        of("<p class=\"{{ a }} b c-{{ d }} <%= e %>\"><p class=\"btn btn-@size @(x ? 1 : 2)\">"),
        ["b", "c-…", "btn", "btn-…"]
    );
    assert!(of("class Foo { bar = 'no' } if (className == 'no') {}").is_empty());
}

#[test]
fn modules_sheets_and_variables_in_code() {
    let text = "import styles from './Card.module.css';\nimport '../base.scss?inline';\n<p className={styles.card + styles['big-one'] + styles[`x-${n}`]} style={{ '--gap': 2, color: 'var(--ink)' }}/>; my.styles.no; i--x; root.style.setProperty('--w', 1)";
    let n = names::read(text);
    let sheets: Vec<_> = n
        .sheets
        .iter()
        .map(|s| (s.target.as_str(), s.name.as_deref()))
        .collect();
    assert_eq!(
        sheets,
        [
            ("./Card.module.css", Some("styles")),
            ("../base.scss", None)
        ]
    );
    let members: Vec<_> = n
        .members
        .iter()
        .map(|(s, m)| (*s, m.name.as_str(), m.begins))
        .collect();
    assert_eq!(
        members,
        [(0, "card", false), (0, "big-one", false), (0, "x-", true)]
    );
    let variables: Vec<_> = n
        .variables
        .iter()
        .map(|v| (v.name.as_str(), v.gives))
        .collect();
    assert_eq!(
        variables,
        [("--gap", true), ("--ink", false), ("--w", true)]
    );
    let n = names::read("<link href=\"/site.css\"><p style=\"--a: 1; --b: 2\">");
    assert_eq!(n.sheets[0].target, "/site.css");
    assert_eq!(n.variables.len(), 2);
    let all: Vec<&str> = words("a 'md:b' styles.card x-y").collect();
    for w in ["a", "md:b", "card", "x-y"] {
        assert!(all.contains(&w), "{w}");
    }
}
