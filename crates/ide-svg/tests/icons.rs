//! What an appearance pack's SVG may be, and that what it may not be is
//! refused before anything is drawn (P4-035, ADR 0065).

use std::time::Instant;

use ide_svg::{Icon, MAX_BYTES, MAX_PIXELS};

fn svg(inner: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">{inner}</svg>"#)
}

fn refused(text: &str) -> String {
    match Icon::parse(text.as_bytes()) {
        Ok(icon) => match icon.draw(MAX_PIXELS) {
            Ok(_) => panic!("accepted: {}", text.chars().take(300).collect::<String>()),
            Err(why) => why.to_string(),
        },
        Err(why) => why.to_string(),
    }
}

fn pixel(raster: &ide_svg::Raster, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * raster.side + x) * 4) as usize;
    raster.rgba[at..at + 4].try_into().unwrap()
}

#[test]
fn shapes_gradients_and_clips_are_drawn_at_the_asked_size() {
    let icon = Icon::parse(
        svg(r##"<title>Mark</title>
            <defs>
              <linearGradient id="a"><stop offset="0" stop-color="#f00"/><stop offset="100%" stop-color="#f00"/></linearGradient>
              <linearGradient id="b" href="#a"/>
              <clipPath id="c"><rect width="8" height="16"/></clipPath>
            </defs>
            <g clip-path="url(#c)" transform="translate(0 0)"><rect width="16" height="16" fill="url(#b)"/></g>"##)
        .as_bytes(),
    )
    .unwrap();
    for side in [14, 16, 32, 128] {
        let r = icon.draw(side).unwrap();
        assert_eq!((r.side, r.rgba.len()), (side, (side * side * 4) as usize));
        assert_eq!(pixel(&r, 1, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(&r, side - 2, 1), [0; 4], "clipped");
    }
    assert!(icon.draw(0).is_err() && icon.draw(129).is_err());
    // As a mask: white where it draws.
    assert_eq!(pixel(&icon.draw(16).unwrap().into_mask(), 1, 1), [255; 4]);
}

#[test]
fn an_icon_that_is_not_square_is_centred() {
    let wide = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 8"><rect width="16" height="8"/></svg>"#;
    let r = Icon::parse(wide.as_bytes()).unwrap().draw(16).unwrap();
    assert_eq!(pixel(&r, 8, 1), [0; 4]);
    assert_eq!(pixel(&r, 8, 8), [0, 0, 0, 255]);
    assert_eq!(pixel(&r, 8, 14), [0; 4]);
}

#[test]
fn icons_as_design_tools_write_them_are_accepted() {
    let text = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- made by hand -->
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="1em" height="1em" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="icon" aria-hidden="true" data-name="x" version="1.1" xml:space="preserve">
  <defs><radialGradient id="a"><stop offset=".5"/></radialGradient><radialGradient id="b" xlink:href="#a"/></defs>
  <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12"/><polyline points="14 2 14 8 20 8"/><circle cx="12" cy="12" r="3" stroke-dasharray="4 2"/>
</svg>"##;
    let r = Icon::parse(text.as_bytes()).unwrap().draw(24).unwrap();
    assert!(r.rgba.chunks(4).any(|p| p[3] > 0));
}

/// Everything on the refused list of the specification, section 9.
#[test]
fn what_could_run_load_or_expand_is_refused() {
    let hostile = [
        r#"<script>alert(1)</script>"#,
        r#"<foreignObject><p xmlns="http://www.w3.org/1999/xhtml"/></foreignObject>"#,
        r#"<image href="http://example.com/a.png"/>"#,
        r#"<image href="data:image/png;base64,AAAA"/>"#,
        r#"<text>hello</text>"#,
        r#"<style>path { fill: red }</style>"#,
        r#"<path style="fill:url(http://example.com)" d="M0 0"/>"#,
        r#"<filter id="f"/>"#,
        r##"<rect width="1" height="1" filter="url(#f)"/>"##,
        r#"<mask id="m"/>"#,
        r##"<rect width="1" height="1" mask="url(#m)"/>"##,
        r#"<pattern id="p"/>"#,
        r##"<g id="a"><rect width="1" height="1"/></g><use href="#a"/>"##,
        r#"<symbol id="s"/>"#,
        r#"<rect width="1" height="1"><animate attributeName="x"/></rect>"#,
        r#"<rect width="1" height="1" onload="x()"/>"#,
        r#"<rect width="1" height="1" fill="url(http://example.com/a#b)"/>"#,
        r#"<rect width="1" height="1" fill="url(file:///etc/passwd)"/>"#,
        r##"<rect width="1" height="1" fill="url(#a) url(http://example.com)"/>"##,
        r#"<linearGradient id="g" href="other.svg#a"/>"#,
        r#"<rect width="1" height="1" color="url(x)"/>"#,
        r#"<a href="http://example.com"><rect width="1" height="1"/></a>"#,
        r#"<svg><rect width="1" height="1"/></svg>"#,
        r#"<?php x ?>"#,
        r#"stray text"#,
        r#"<x:rect xmlns:x="http://example.com/x"/>"#,
        r#"<rect width="1" height="1" x:y="1" xmlns:x="http://example.com/x"/>"#,
        r#"<rect id="a" width="1" height="1"/><rect id="a" width="1" height="1"/>"#,
    ];
    for inner in hostile {
        refused(&svg(inner));
    }
    for whole in [
        "",
        "not xml",
        "<html/>",
        r#"<svg viewBox="0 0 1 1"/>"#,
        r#"<?xml-stylesheet href="a.css"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
        r#"<!DOCTYPE svg><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
        r#"<!DOCTYPE svg [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><title>&b;</title></svg>"#,
    ] {
        refused(whole);
    }
    // Compressed SVG is not unpacked.
    assert!(Icon::parse(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn sizes_transforms_and_far_away_drawings_are_bounded() {
    for (w, h) in [
        ("0", "16"),
        ("-1", "16"),
        ("1025", "16"),
        ("NaN", "1"),
        ("1e40", "1"),
        ("inf", "1"),
    ] {
        refused(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"/>"#
        ));
        refused(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"/>"#
        ));
    }
    refused(r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#);
    for transform in [
        "scale(0)",
        "scale(0.0001)",
        "scale(2000)",
        "scale(1 0)",
        "matrix(1 1 1 1 0 0)",
        "scale(1e200)",
        "translate(1e300 0) scale(1e300)",
        "nonsense(1)",
        "translate(1000 0)",
    ] {
        refused(&svg(&format!(
            r#"<rect width="4" height="4" transform="{transform}"/>"#
        )));
    }
    // Scales that multiply through groups end outside the box.
    refused(&svg(
        r#"<g transform="scale(900)"><g transform="scale(900)"><rect width="4" height="4"/></g></g>"#,
    ));
    refused(&svg(r#"<rect x="-100" width="4" height="4"/>"#));
    refused(&svg(r#"<path stroke="red" stroke-width="17" d="M0 0h1"/>"#));
    refused(&svg(r#"<path stroke="red" stroke-width="-1" d="M0 0h1"/>"#));
    refused(&svg(r#"<rect width="100%" height="1"/>"#));
    // The renderer does not finish an arc like this one (found by the
    // fuzzer): it must not get to see it.
    for path in [
        "M14 2a2 1e38 0 0 0-2 2",
        "M0 0A1e38 1e38 0 0 0 9 9",
        "M1e30 0h1",
        "M0 0q1e9 0 1 1",
    ] {
        refused(&svg(&format!(r#"<path d="{path}"/>"#)));
    }
    refused(&svg(r#"<circle r="1e30"/>"#));
    refused(&svg(r#"<polygon points="0,0 1e30,0 1,1"/>"#));
    // Reaching a little outside is ordinary.
    Icon::parse(svg(r#"<circle cx="8" cy="8" r="12"/>"#).as_bytes()).unwrap();
}

#[test]
fn references_cannot_go_round_or_multiply() {
    let gradient = |id: &str, to: &str| format!(r##"<linearGradient id="{id}" href="#{to}"/>"##);
    refused(&svg(&gradient("a", "a")));
    refused(&svg(&(gradient("a", "b") + &gradient("b", "a"))));
    let chain = |n: usize| {
        (0..n)
            .map(|i| gradient(&format!("g{i}"), &format!("g{}", i + 1)))
            .collect::<String>()
    };
    Icon::parse(svg(&chain(4)).as_bytes()).unwrap();
    refused(&svg(&chain(6)));
    refused(&svg(
        &r##"<rect width="1" height="1" fill="url(#a)"/>"##.repeat(65)
    ));
    // A clip in a clip in a clip, each used many times.
    let mut nested = String::new();
    for i in 0..4 {
        let shapes = format!(
            r##"<rect width="9" height="9" clip-path="url(#c{})"/>"##,
            i + 1
        )
        .repeat(if i == 3 { 1 } else { 12 });
        nested += &format!(r#"<clipPath id="c{i}">{shapes}</clipPath>"#);
    }
    nested += r##"<rect width="9" height="9" clip-path="url(#c0)"/>"##;
    refused(&svg(&nested));
    // A reference to nothing is harmless.
    Icon::parse(svg(r##"<rect width="9" height="9" fill="url(#none)"/>"##).as_bytes()).unwrap();
}

#[test]
fn counts_are_bounded() {
    let too_big = svg(&" ".repeat(MAX_BYTES));
    assert_eq!(refused(&too_big), "larger than 64 KiB");
    refused(&svg(&"<g/>".repeat(4096)));
    refused(&svg(&("<g>".repeat(16) + &"</g>".repeat(16))));
    // As deep as the bytes allow: refused without using the stack.
    refused(&svg(&("<g>".repeat(9000) + &"</g>".repeat(9000))));
    let commands = format!(r#"<path d="M0 0{}"/>"#, "h1".repeat(8000));
    refused(&svg(&commands.repeat(5)));
    refused(&svg(&format!(r#"<path d="M0 0{}"/>"#, "h1".repeat(9000))));
    refused(&svg(&format!(
        r#"<path d="M0 0{}"/>"#,
        "a1 1 0 0 0 1 1".repeat(900)
    )));
    // Each took a piece of the stack.
    let closed = |times: usize| svg(&format!(r#"<path d="M0 0h9v9{}"/>"#, "z".repeat(times)));
    assert_eq!(
        refused(&closed(9000)),
        "closes a path more than 64 times in a row"
    );
    refused(&closed(65));
    Icon::parse(closed(64).as_bytes()).unwrap();
    let stops = r#"<stop offset="0"/>"#.repeat(33);
    refused(&svg(&format!(
        r#"<linearGradient id="a">{stops}</linearGradient>"#
    )));
    refused(&svg(
        r#"<path stroke="red" stroke-dasharray="0.0001" d="M0 0h16"/>"#,
    ));
    refused(&svg(
        r#"<g stroke="red" stroke-dasharray="4"><path d="M0 0h16"/></g>"#,
    ));
}

/// What is accepted stays within the time a slow asset is given (50 ms in
/// the specification) at the largest size. Measured, with room for a busy
/// machine; the count of pixel operations is what is enforced.
#[test]
#[ignore = "a measurement, not a check"]
fn the_most_expensive_accepted_icons_take_this_long() {
    let full = r##"<path fill="#123" fill-opacity=".5" d="M0 0C5 9 9 5 16 16C9 9 5 5 0 16Z"/>"##;
    let cases = [
        ("shapes", svg(&full.repeat(700))),
        (
            "layers",
            svg(&format!(r#"<g opacity=".5">{full}</g>"#).repeat(330)),
        ),
        (
            "segments",
            svg(&format!(
                r#"<path stroke="red" stroke-width="2" d="M0 0{}"/>"#,
                "q4 9 1 1-9-4-1-1".repeat(1000)
            )),
        ),
        (
            "dashes",
            svg(&r#"<path stroke="red" stroke-dasharray="0.25" d="M-20 0L36 16"/>"#.repeat(80)),
        ),
    ];
    for (name, text) in cases {
        let start = Instant::now();
        let icon = Icon::parse(text.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let parsed = start.elapsed();
        let start = Instant::now();
        let drawn = icon.draw(MAX_PIXELS).map(|_| ());
        println!(
            "{name}: {} bytes, parse {parsed:?}, draw {:?}, cost {} {drawn:?}",
            text.len(),
            start.elapsed(),
            icon.cost(MAX_PIXELS)
        );
    }
}
