use super::*;

fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse(e.at.start));
    let mut out = text.to_owned();
    for edit in edits {
        out.replace_range(edit.at, &edit.with);
    }
    out
}

fn said(texts: &Texts) -> Vec<String> {
    (texts.entries.iter())
        .map(|e| match &e.form {
            Some(form) => format!("{}[{form}]={}", e.key, e.text),
            None => format!("{}={}", e.key, e.text),
        })
        .collect()
}

fn new(key: &str, text: &str) -> New {
    New {
        key: key.into(),
        texts: vec![(None, text.into())],
        note: None,
    }
}

const RESX: &str = "<?xml version=\"1.0\"?>\r\n<root>\r\n  <!-- kept -->\r\n  <resheader name=\"version\">\r\n    <value>2.0</value>\r\n  </resheader>\r\n  <data name=\"Title\" xml:space=\"preserve\">\r\n    <value>Tea &amp; more</value>\r\n    <comment>The window</comment>\r\n  </data>\r\n  <data name=\"Icon\" type=\"System.Drawing.Icon\"><value>x</value></data>\r\n  <data name=\"Empty\" xml:space=\"preserve\"><value /></data>\r\n</root>\r\n";

#[test]
fn resx_keeps_all_that_is_not_changed() {
    let texts = read(Format::Resx, RESX);
    assert_eq!(said(&texts), ["Title=Tea & more", "Empty="]);
    assert_eq!(texts.entries[0].note.as_deref(), Some("The window"));
    let out = apply(
        RESX,
        set(Format::Resx, RESX, &texts.entries[0], "A < B").unwrap(),
    );
    assert_eq!(out, RESX.replace("Tea &amp; more", "A &lt; B"));
    let out = apply(
        RESX,
        set(Format::Resx, RESX, &texts.entries[1], "x").unwrap(),
    );
    assert_eq!(out, RESX.replace("<value />", "<value>x</value>"));
    let out = apply(
        RESX,
        add(Format::Resx, RESX, &new("Sub", "S"), &["Title"]).unwrap(),
    );
    assert!(out.contains("</data>\r\n  <data name=\"Sub\" xml:space=\"preserve\">\r\n    <value>S</value>\r\n  </data>\r\n  <data name=\"Icon\""), "{out}");
    let out = apply(RESX, remove(Format::Resx, RESX, "Title").unwrap());
    assert!(!out.contains("Title") && out.contains("</resheader>\r\n  <data name=\"Icon\""));
    let out = apply(RESX, rename(Format::Resx, RESX, "Title", "Name").unwrap());
    assert_eq!(out, RESX.replace("\"Title\"", "\"Name\""));
    assert!(add(Format::Resx, RESX, &new("Title", "S"), &[]).is_err());
    let empty = blank(Format::Resx, RESX, &Locale::of("de").unwrap());
    assert!(read(Format::Resx, &empty).whole() && empty.contains("resheader"));
    let out = apply(
        &empty,
        add(Format::Resx, &empty, &new("Title", "T"), &[]).unwrap(),
    );
    assert_eq!(said(&read(Format::Resx, &out)), ["Title=T"]);
    let broken = read(Format::Resx, "<root>\n<data name='a'>\n</root>");
    assert_eq!(broken.faults.len(), 1);
}

#[test]
fn android_writes_what_it_reads() {
    let text = "<resources>\n    <!-- On the door -->\n    <string name=\"hi\">It\\'s \\\"open\\\"\\n  now</string>\n    <string name=\"id\" translatable=\"false\">x</string>\n    <string name=\"b\">A <b>bold</b> word</string>\n    <plurals name=\"cups\">\n        <item quantity=\"one\">%d cup</item>\n        <item quantity=\"other\">%d cups</item>\n    </plurals>\n</resources>\n";
    let texts = read(Format::Android, text);
    assert_eq!(
        said(&texts),
        [
            "hi=It's \"open\"\n now",
            "id=x",
            "b=A bold word",
            "cups[one]=%d cup",
            "cups[other]=%d cups"
        ]
    );
    assert_eq!(texts.entries[0].note.as_deref(), Some("On the door"));
    assert!(texts.entries[1].fixed && texts.entries[2].rich);
    assert!(set(Format::Android, text, &texts.entries[2], "x").is_err());
    for value in ["Don't \"x\" & <y>", "@home", "a  b ", "\\ \n"] {
        let out = apply(
            text,
            set(Format::Android, text, &texts.entries[0], value).unwrap(),
        );
        assert_eq!(read(Format::Android, &out).entries[0].text, value, "{out}");
    }
    let forms = [("one", "1"), ("other", "n")].map(|(f, t)| (Some(f.to_owned()), t.to_owned()));
    let cups = New {
        key: "pots".into(),
        texts: forms.into(),
        note: None,
    };
    let out = apply(
        text,
        add(Format::Android, text, &cups, &["nope", "hi"]).unwrap(),
    );
    assert!(
        out.contains(
            "</string>\n    <plurals name=\"pots\">\n        <item quantity=\"one\">1</item>\n"
        ),
        "{out}"
    );
    let out = apply(text, remove(Format::Android, text, "cups").unwrap());
    assert!(out.ends_with("word</string>\n</resources>\n"), "{out}");
}

#[test]
fn json_is_changed_where_it_stands() {
    let text = "{\n  \"title\": \"Tea\",\n  \"cart\": {\n    \"empty\": \"No\\ttea\",\n    \"list\": [\"a\", \"b\"]\n  },\n  \"n\": 1.0\n}\n";
    let texts = read(Format::Json, text);
    assert_eq!(
        said(&texts),
        [
            "title=Tea",
            "cart.empty=No\ttea",
            "cart.list[0]=a",
            "cart.list[1]=b"
        ]
    );
    let out = apply(
        text,
        add(
            Format::Json,
            text,
            &new("cart.full", "\"Ja\" ü"),
            &["cart.empty"],
        )
        .unwrap(),
    );
    assert!(
        out.contains("tea\",\n    \"full\": \"\\\"Ja\\\" ü\",\n    \"list\""),
        "{out}"
    );
    let out = apply(
        text,
        add(Format::Json, text, &new("a.b.c", "x"), &["title"]).unwrap(),
    );
    assert!(
        out.contains(
            "\"Tea\",\n  \"a\": {\n    \"b\": {\n      \"c\": \"x\"\n    }\n  },\n  \"cart\""
        ),
        "{out}"
    );
    assert!(add(Format::Json, text, &new("title.x", "x"), &[]).is_err());
    assert!(add(Format::Json, text, &new("cart", "x"), &[]).is_err());
    let out = apply(text, remove(Format::Json, text, "title").unwrap());
    assert!(out.starts_with("{\n  \"cart\""));
    let out = apply(
        text,
        rename(Format::Json, text, "cart.empty", "cart.none").unwrap(),
    );
    assert_eq!(out, text.replace("empty", "none"));
    assert!(rename(Format::Json, text, "cart.empty", "other.none").is_err());
    // All in one line, nothing in it, and keys with dots.
    for (text, key, want) in [
        ("{\"a\":\"b\"}", "c", "{\"a\":\"b\", \"c\": \"x\"}"),
        ("{}\n", "c", "{\n  \"c\": \"x\"\n}\n"),
        ("{\"a.b\":\"b\"}", "a.c", "{\"a.b\":\"b\", \"a.c\": \"x\"}"),
    ] {
        assert_eq!(
            apply(text, add(Format::Json, text, &new(key, "x"), &[]).unwrap()),
            want
        );
    }
    for broken in [
        "{\"a\": }",
        "{\"a\" \"b\"}",
        "[1]",
        "{\"a\": \"b\"",
        "{} x",
        "",
    ] {
        assert!(!read(Format::Json, broken).whole(), "{broken}");
    }
    let deep = "{\"a\":".repeat(5_000);
    assert!(!read(Format::Json, &deep).whole());
}

#[test]
fn notes_of_flutter_and_of_browsers() {
    let arb =
        "{\"@@locale\": \"de\", \"hi\": \"Hallo {name}\", \"@hi\": {\"description\": \"Above\"}}";
    let texts = read(Format::Json, arb);
    assert_eq!(said(&texts), ["hi=Hallo {name}"]);
    assert_eq!(texts.entries[0].note.as_deref(), Some("Above"));
    assert_eq!(texts.language.as_deref(), Some("de"));
    let browser = "{\n  \"name\": {\n    \"message\": \"Tea\",\n    \"description\": \"D\"\n  }\n}";
    assert_eq!(said(&read(Format::Json, browser)), ["name=Tea"]);
    let out = apply(
        browser,
        add(Format::Json, browser, &new("x.y", "z"), &[]).unwrap(),
    );
    assert!(
        out.ends_with("  },\n  \"x.y\": {\n    \"message\": \"z\"\n  }\n}"),
        "{out}"
    );
}

const PO: &str = "msgid \"\"\nmsgstr \"\"\n\"Language: de\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n#. Shown above\n#: a.py:1\n#, fuzzy, python-format\n#| msgid \"Old\"\nmsgid \"Hi %(name)s\"\nmsgstr \"Hallo\"\n\nmsgctxt \"menu\"\nmsgid \"One\"\nmsgid_plural \"\"\n\"Many\"\nmsgstr[0] \"Ein\"\nmsgstr[1] \"Vie\"\n\"le\"\n\n#~ msgid \"gone\"\n#~ msgstr \"weg\"\n";

#[test]
fn gettext_is_read_and_written() {
    let texts = read(Format::Po, PO);
    assert_eq!(
        said(&texts),
        [
            "Hi %(name)s=Hallo",
            "menu\u{4}One[0]=Ein",
            "menu\u{4}One[1]=Viele"
        ]
    );
    assert_eq!(
        (texts.forms, texts.language.as_deref()),
        (Some(2), Some("de"))
    );
    assert!(texts.entries[0].unsure && texts.whole());
    assert_eq!(texts.entries[1].plural.as_deref(), Some("Many"));
    let out = apply(
        PO,
        set(Format::Po, PO, &texts.entries[0], "Hallo %(name)s").unwrap(),
    );
    let want = PO
        .replace("fuzzy, ", "")
        .replace("#| msgid \"Old\"\n", "")
        .replace("\"Hallo\"", "\"Hallo %(name)s\"");
    assert_eq!(out, want);
    let out = apply(PO, set(Format::Po, PO, &texts.entries[2], "a\nb").unwrap());
    assert!(
        out.contains("msgstr[1] \"\"\n\"a\\n\"\n\"b\"\n\n#~"),
        "{out}"
    );
    let out = apply(
        PO,
        add(Format::Po, PO, &new("x\u{4}New", "Neu"), &[]).unwrap(),
    );
    assert!(out.ends_with("weg\"\n\nmsgctxt \"x\"\nmsgid \"New\"\nmsgstr \"Neu\"\n"));
    let polish = blank(Format::Po, PO, &Locale::of("pl").unwrap());
    let texts = read(Format::Po, &polish);
    assert!(
        texts.entries.iter().all(|e| e.text.is_empty() && !e.unsure),
        "{polish}"
    );
    assert_eq!(
        (texts.forms, texts.language.as_deref()),
        (Some(3), Some("pl"))
    );
    assert!(!read(Format::Po, "msgid \"a\nmsgstr \"\"\n").whole());
    assert!(rename(Format::Po, PO, "Hi %(name)s", "x").is_err());
}

#[test]
fn java_properties() {
    let text =
        "# Above\ntitle = Tea\nlong: one \\\n    two\na\\ b=\\u00e4 \\ud83c\\udf75\nempty\n\n! x\n";
    let texts = read(Format::Properties, text);
    assert_eq!(
        said(&texts),
        ["title=Tea", "long=one two", "a b=ä 🍵", "empty="]
    );
    assert_eq!(texts.entries[0].note.as_deref(), Some("Above"));
    let out = apply(
        text,
        set(Format::Properties, text, &texts.entries[1], " ü\\\n").unwrap(),
    );
    assert!(out.contains("long: \\ \\u00fc\\\\\\n\na\\ b"), "{out}");
    assert_eq!(read(Format::Properties, &out).entries[1].text, " ü\\\n");
    let out = apply(
        text,
        add(Format::Properties, text, &new("k:1", "v"), &["title"]).unwrap(),
    );
    assert!(out.contains("= Tea\nk\\:1 = v\nlong"), "{out}");
    let out = apply(text, remove(Format::Properties, text, "title").unwrap());
    assert!(out.starts_with("long"), "{out}");
    let out = apply(
        "a=b",
        add(Format::Properties, "a=b", &new("c", "d"), &[]).unwrap(),
    );
    assert_eq!(out, "a=b\nc=d\n");
}

#[test]
fn names_say_the_language() {
    for (code, want) in [
        ("de", Some("de")),
        ("de-AT", Some("de-AT")),
        ("pt_br", Some("pt-BR")),
        ("zh-Hans-CN", Some("zh-Hans-CN")),
        ("pt-rBR", Some("pt-BR")),
        ("b+sr+Latn", Some("sr-Latn")),
        ("es-419", Some("es-419")),
        ("ca@valencia", Some("ca")),
        ("iw", Some("he")),
        ("DE", None),
        ("night", None),
        ("Designer", None),
        ("v21", None),
        ("", None),
    ] {
        assert_eq!(Locale::of(code).map(|l| l.tag()).as_deref(), want, "{code}");
    }
    let paths = [
        "src/Strings.resx",
        "src/Strings.de.resx",
        "src/locales/en.json",
        "src/locales/pt_BR.json",
        "web/i18n/en/common.json",
        "web/i18n/de/common.json",
        "po/de.po",
        "po/shop.pot",
        "app/locale/de/LC_MESSAGES/django.po",
        "app/locale/django.pot",
        "x/messages_de_AT.properties",
        "x/messages.properties",
        "gradle.properties",
        "res/values/strings.xml",
        "res/values-b+sr+Latn/strings.xml",
        "res/values-night/colors.xml",
        "tsconfig.json",
        "data/en.json",
        "lib/app_en.arb",
    ];
    let found = places(&paths);
    let names: Vec<String> = (found.iter())
        .map(|p| {
            p.as_ref().map_or_else(
                || "-".into(),
                |p| {
                    let locale = p.locale.as_ref().map_or("none".into(), Locale::tag);
                    format!("{} {locale}", p.name())
                },
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            "src/Strings.resx none",
            "src/Strings.resx de",
            "src/locales/….json en",
            "src/locales/….json pt-BR",
            "web/i18n/common.json en",
            "web/i18n/common.json de",
            "po/….po de",
            "po/….po none",
            "app/locale/LC_MESSAGES/django.po de",
            "app/locale/LC_MESSAGES/django.po none",
            "x/messages.properties de-AT",
            "x/messages.properties none",
            "-",
            "res/values/strings.xml none",
            "res/values/strings.xml sr-Latn",
            "-",
            "-",
            "-",
            "lib/app_….arb en",
        ]
    );
    let austria = Locale::of("de-AT").unwrap();
    let path = |n: usize, like| found[n].as_ref().unwrap().path_for(&austria, like);
    assert_eq!(path(0, None), "src/Strings.de-AT.resx");
    assert_eq!(path(2, Some("pt_BR")), "src/locales/de_AT.json");
    assert_eq!(path(4, None), "web/i18n/de-AT/common.json");
    assert_eq!(path(8, None), "app/locale/de_AT/LC_MESSAGES/django.po");
    assert_eq!(path(11, None), "x/messages_de_AT.properties");
    assert_eq!(path(13, None), "res/values-de-rAT/strings.xml");
}

/// Each language with its findings: the kind, the key and what it says.
fn findings(format: Format, files: &[(&str, &str)], reference: Option<usize>) -> Vec<String> {
    let read: Vec<(Option<Locale>, Texts)> = (files.iter())
        .map(|(l, t)| (Locale::of(l), read(format, t)))
        .collect();
    let all: Vec<Language<'_>> = (read.iter())
        .map(|(locale, texts)| Language {
            locale: locale.as_ref(),
            texts,
        })
        .collect();
    (check(format, &all, reference).into_iter())
        .map(|f| format!("{} {:?} {}: {}", files[f.language].0, f.kind, f.key, f.says))
        .collect()
}

#[test]
fn a_wider_language_is_used_before_a_text_is_missing() {
    let files = [
        ("", "a=A {0}\nb=B\nc=C\n"),
        ("de", "a=Ä\nb=\nx=X\n"),
        ("de_AT", "a=Ö {0} {1}\na=Ö {0}\n"),
    ];
    assert_eq!(
        findings(Format::Properties, &files, Some(0)),
        [
            "de Missing c: There is no text in this language.",
            "de Empty b: There is no text, and it is shown like this.",
            "de Extra x: The language that all are compared with does not have this key.",
            "de Values a: {0} is not in this text.",
            "de_AT Missing b: There is no text in this language.",
            "de_AT Missing c: There is no text in this language.",
            "de_AT Twice a: The file has this key twice. Only one of the texts is used.",
            "de_AT Values a: {1} has no value here.",
        ]
    );
}

#[test]
fn forms_of_numbers_are_those_of_the_language() {
    let en = "{\"cup_one\": \"{{count}} cup\", \"cup_other\": \"{{count}} cups\", \"x\": \"X\"}";
    let pl = "{\"cup_one\": \"kubek\", \"cup_few\": \"{{count}} kubki\", \"cup_other\": \"{{n}} k\", \"x\": \"X\"}";
    assert_eq!(
        findings(
            Format::Json,
            &[
                ("en", en),
                ("pl", pl),
                ("ja", "{\"x\":\"X\",\"cup_other\":\"{{count}}\"}")
            ],
            Some(0)
        ),
        [
            "pl Values cup_other: {{count}} is not in this text, and {{n}} has no value here.",
            "pl Forms cup_many: The language has a form of its own for “many”, and it has no text.",
        ]
    );
    let en = "{\"a\": \"{n, plural, =0 {no} one {# '{x}'} other {# of {who}}}\", \"b\": \"{d, date, short}\"}";
    let ru = "{\"a\": \"{n, plural, one {#} other {# {who}}}\", \"b\": \"{d, date\"}";
    assert_eq!(
        findings(Format::Json, &[("en", en), ("ru", ru)], Some(0)),
        [
            "ru Forms a: The language also needs a text of n for: few, many.",
            "ru Broken b: A { is not closed.",
        ]
    );
    let of = |items: &str| format!("<resources><plurals name=\"c\">{items}</plurals></resources>");
    let item = |q: &str, t: &str| format!("<item quantity=\"{q}\">{t}</item>");
    let en = of(&(item("one", "%d cup") + &item("other", "%1$d cups")));
    let cs = of(&(item("one", "sálek") + &item("other", "%s")));
    assert_eq!(
        findings(Format::Android, &[("", &en), ("cs", &cs)], Some(0)),
        [
            "cs Values c: %1$d is not in this text, and %1$s has no value here.",
            "cs Forms c: The language also needs a text for: few.",
        ]
    );
}

#[test]
fn gettext_says_by_what_rules() {
    let de = PO
        .replace("fuzzy, ", "")
        .replace("msgstr[1]", "msgstr[2] \"x\"\nmsgstr[1]");
    assert_eq!(
        findings(Format::Po, &[("de", &de)], None),
        [
            "de Values Hi %(name)s: %(name)s is not in this text.",
            "de Forms menu\u{4}One: The head of the file says that the language has 2 forms, and here are 3.",
        ]
    );
    let template = "msgid \"\"\nmsgstr \"\"\n\nmsgid \"New\"\nmsgstr \"\"\n";
    let all = findings(Format::Po, &[("", template), ("de", PO)], Some(0));
    let kinds: Vec<&str> = all.iter().map(|f| f.split(": ").next().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "de Missing New",
            "de Unsure Hi %(name)s",
            "de Extra Hi %(name)s",
            "de Extra menu\u{4}One"
        ]
    );
}

#[test]
fn places_for_values() {
    let names = |syntax, text: &str| {
        let holes = holes(syntax, text).unwrap();
        holes.names.into_iter().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(names(Syntax::Numbered, "{0:N2} {{1}} {2}"), "0 2");
    assert_eq!(names(Syntax::Braces, "{} {a} {}"), "0 1 a");
    assert_eq!(names(Syntax::Double, "{{a}} {{- b.c }} {d}"), "a b.c");
    assert_eq!(names(Syntax::Printf, "%s 100%% %2$d %5.2f"), "1:s 2:d 2:f");
    assert_eq!(names(Syntax::Printf, "50 % de rabais"), "");
    assert_eq!(names(Syntax::Python, "%(a)s %(b)d"), "a b");
    assert_eq!(names(Syntax::Percent, "%{a}"), "a");
    assert_eq!(
        names(Syntax::Icu, "It''s '{x}' {a, number, ::currency/EUR} {b}"),
        "a b"
    );
    for broken in [
        "{",
        "}",
        "{a",
        "{a, plural}",
        "{a b}",
        "{a, select, x {y}}",
        "{}",
    ] {
        assert!(holes(Syntax::Icu, broken).is_err(), "{broken}");
    }
}

#[test]
fn a_source_says_what_it_asks_for() {
    let of = |ending: &str, text: &str| {
        let uses = uses(ending, text, &["Strings".to_owned()]);
        let keys: Vec<String> = uses
            .lookups
            .iter()
            .map(|l| {
                assert!(text[l.at.clone()].starts_with(&l.key[..1]));
                l.key.clone()
            })
            .collect();
        (keys.join(" "), uses.dynamic)
    };
    let web = "t('a.b'); format('no'); this.$t(\"c\", 1); t(`d`); t(`e${x}`); t('f' + y); t(z); <Trans i18nKey=\"g\"/> intl.formatMessage({ id: 'h' }); {{ 'i' | translate }} get('no')";
    assert_eq!(of("tsx", web), ("a.b c d g h i".into(), 3));
    let net = "Strings.Title + _localizer[\"Hi {0}\"] + rm.GetString(name) + Strings.ResourceManager + MyStrings.No";
    assert_eq!(of("cs", net), ("Title Hi {0}".into(), 1));
    assert_eq!(
        of(
            "java",
            "ctx.getString(R.string.hi); m.getMessage(\"k\", null); @Size(message = \"{v.size}\")"
        )
        .0,
        "hi k v.size"
    );
    assert_eq!(of("xml", "android:text=\"@string/hi\""), ("hi".into(), 0));
    assert_eq!(
        of("py", "_('Hi') + gettext(\"Yo\") + my_('no') + _(x)"),
        ("Hi Yo".into(), 1)
    );
    assert_eq!(of("rs", "t('a')"), (String::new(), 0));
}

#[test]
fn nothing_breaks_on_half_a_file() {
    for (format, text) in [
        (Format::Resx, RESX),
        (Format::Po, PO),
        (Format::Json, "{\"a\": {\"b\": \"ä\\u00e4\"}}"),
        (Format::Properties, "a=\\u00e4\\\n b\n"),
    ] {
        for cut in (0..text.len()).filter(|n| text.is_char_boundary(*n)) {
            let part = &text[..cut];
            let texts = read(format, part);
            for e in &texts.entries {
                let _ = set(format, part, e, "x").unwrap();
                let _ = remove(format, part, &e.key);
            }
            let _ = add(format, part, &new("z", "x"), &[]);
            let _ = blank(format, part, &Locale::of("fr").unwrap());
            let _ = uses("html", part, &[]);
        }
    }
}
