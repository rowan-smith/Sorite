//! An `<svg>` as pages and components write it (P4E-032).

use ide_svg::{Icon, describe, element};

fn checked(text: &str) -> String {
    let (xml, _) = element(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    Icon::parse(xml.as_bytes()).unwrap_or_else(|e| panic!("{xml}: {e}"));
    xml
}

fn refused(text: &str) -> String {
    element(text).unwrap_err().to_string()
}

#[test]
fn a_page_leaves_the_namespace_out() {
    let text = r#"<svg viewBox="0 0 8 8" class="a" onclick="x()"><path d="M0 0h8v8z"/></svg> rest"#;
    let (xml, taken) = element(text).unwrap();
    assert_eq!(
        xml,
        r#"<svg viewBox="0 0 8 8" xmlns="http://www.w3.org/2000/svg"><path d="M0 0h8v8z"/></svg>"#
    );
    assert_eq!(&text[taken..], " rest");
    checked(text);
}

#[test]
fn a_component_writes_its_names_another_way() {
    let xml = checked(
        r#"<svg
            xmlns="http://www.w3.org/2000/svg" className={cx("a", { b: c })}
            width={size} height={24} viewBox="0 0 24 24" {...props}
            onClick={() => { open("}") }}
        >
            {/* the roof */}
            <path strokeWidth={2} strokeLinecap='round' stroke={colour} fill="none" d="M3 10l9-7 9 7"/>
        </svg>"#,
    );
    for has in [
        r#"height="24""#,
        r#"stroke-width="2""#,
        r#"stroke-linecap="round""#,
        r#"stroke="currentColor""#,
    ] {
        assert!(xml.contains(has), "{has}: {xml}");
    }
    for not in ["className", "props", "onClick", "roof", "width={"] {
        assert!(!xml.contains(not), "{not}: {xml}");
    }
    assert_eq!(xml.matches("xmlns=").count(), 1);
}

#[test]
fn what_a_program_decides_is_not_guessed() {
    for text in [
        r#"<svg viewBox="0 0 8 8"><path d={shape}/></svg>"#,
        r#"<svg viewBox="0 0 8 8">{children}</svg>"#,
        r#"<svg viewBox="0 0 8 8"><path {...rest} d="M0 0"/></svg>"#,
        r#"<svg viewBox={box}><path d="M0 0"/></svg>"#,
        r#"<svg viewBox="0 0 8 8"><path d={`M0 ${y}`}/></svg>"#,
    ] {
        assert!(refused(text).contains("a program decides"), "{text}");
    }
    assert!(refused("<svg><g></svg>").contains("fit together"));
}

#[test]
fn an_element_cut_anywhere_is_refused() {
    let text = r#"<svg a={"}"} b='é' c=d><!-- é --><g fill="a"/>{/* é */}é</svg>"#;
    assert!(element(text).is_ok());
    for (at, _) in text.char_indices() {
        assert!(element(&text[..at]).is_err(), "{at}");
    }
}

#[test]
fn what_it_holds_is_still_checked() {
    for text in [
        r#"<svg viewBox="0 0 8 8"><script>x</script></svg>"#,
        r#"<svg viewBox="0 0 8 8"><image href="https://example.org/a.png"/></svg>"#,
        r#"<svg viewBox="0 0 8 8"><foreignObject/></svg>"#,
    ] {
        let (xml, _) = element(text).unwrap();
        assert!(Icon::parse(xml.as_bytes()).is_err(), "{xml}");
        assert!(describe(xml.as_bytes()).is_err(), "{xml}");
    }
}

#[test]
fn its_box_and_colours_are_named_once() {
    let about = describe(
        br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0  0 8 8" fill="none"><path fill="#f00" d="M0 0h8v8z"/><path fill="#f00" stroke="currentColor" d="M0 0h8v8z"/></svg>"##,
    )
    .unwrap();
    assert_eq!(about.view, "0 0 8 8");
    assert_eq!(about.colours, ["#f00", "currentColor"]);
}
