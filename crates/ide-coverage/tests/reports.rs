//! The three report formats, their merges and their bounds.

use ide_coverage::{CoverageError, Format, LineHits, MAX_FILES, MAX_REPORT_BYTES, parse, sniff};

const LCOV: &str = "\
TN:
SF:/work/src/lib.rs
FN:3,cart::add
FN:9,9,cart::empty
FNDA:2,cart::add
FNDA:0,cart::empty
DA:3,2
DA:4,2
DA:5,0
DA:9,0
BRDA:4,0,0,1
BRDA:4,0,1,-
LF:4
LH:2
end_of_record
SF:/work/src/main.rs
DA:1,1
end_of_record
";

#[test]
fn lcov_lines_branches_and_functions() {
    let report = parse(LCOV.as_bytes()).unwrap();
    assert_eq!(report.format, Format::Lcov);
    assert!(report.exact_counts);
    assert_eq!(report.files.len(), 2);
    let lib = &report.files[0];
    assert_eq!(lib.path, "/work/src/lib.rs");
    assert_eq!(
        lib.lines.get(&4),
        Some(&LineHits {
            hits: 2,
            branches: Some((1, 2))
        })
    );
    assert_eq!(lib.lines.get(&5).map(|l| l.hits), Some(0));
    let t = lib.totals();
    assert_eq!((t.lines.covered, t.lines.total), (2, 4));
    assert_eq!((t.branches.covered, t.branches.total), (1, 2));
    assert_eq!((t.functions.covered, t.functions.total), (1, 2));
    let empty = lib
        .functions
        .iter()
        .find(|f| f.name == "cart::empty")
        .unwrap();
    assert_eq!((empty.line, empty.hits), (Some(9), 0));
    let all = report.totals();
    assert_eq!((all.lines.covered, all.lines.total), (3, 5));
    assert_eq!(all.lines.percent(), Some(60.0));
}

#[test]
fn records_of_one_file_from_several_binaries_merge() {
    let text = "\
SF:a.rs
DA:1,1
DA:2,0
BRDA:2,0,0,0
BRDA:2,0,1,-
end_of_record
SF:a.rs
DA:2,3
BRDA:2,0,0,1
BRDA:2,0,1,-
end_of_record
";
    let report = parse(text.as_bytes()).unwrap();
    assert_eq!(report.files.len(), 1);
    let a = &report.files[0];
    assert_eq!(a.lines[&1].hits, 1);
    assert_eq!(a.lines[&2].hits, 3);
    // The same two branches, not four: the better count stands.
    assert_eq!(a.lines[&2].branches, Some((1, 2)));
}

const COBERTURA: &str = r#"<?xml version="1.0" ?>
<!DOCTYPE coverage SYSTEM "http://cobertura.sourceforge.net/xml/coverage-04.dtd">
<coverage line-rate="0.5" branch-rate="0.5" version="1.9" timestamp="1">
  <sources><source>/work/shop</source></sources>
  <packages>
    <package name="shop">
      <classes>
        <class name="Cart" filename="Cart.cs" line-rate="0.5">
          <methods>
            <method name="Add" signature="(I)V">
              <lines><line number="5" hits="3"/><line number="6" hits="3"/></lines>
            </method>
            <method name="Clear" signature="()V">
              <lines><line number="10" hits="0"/></lines>
            </method>
          </methods>
          <lines>
            <line number="5" hits="3"/>
            <line number="6" hits="3" branch="true" condition-coverage="50% (1/2)"/>
            <line number="10" hits="0"/>
          </lines>
        </class>
        <class name="Cart.Inner" filename="Cart.cs">
          <lines><line number="20" hits="1"/></lines>
        </class>
      </classes>
    </package>
  </packages>
</coverage>
"#;

#[test]
fn cobertura_with_an_external_document_type() {
    assert_eq!(sniff(COBERTURA), Some(Format::Cobertura));
    let report = parse(COBERTURA.as_bytes()).unwrap();
    assert_eq!(report.sources, vec!["/work/shop".to_owned()]);
    assert_eq!(report.files.len(), 1, "classes of one file merge");
    let cart = &report.files[0];
    assert_eq!(cart.path, "Cart.cs");
    assert_eq!(cart.lines[&6].branches, Some((1, 2)));
    assert_eq!(cart.lines[&20].hits, 1);
    let t = cart.totals();
    assert_eq!((t.lines.covered, t.lines.total), (3, 4));
    assert_eq!((t.functions.covered, t.functions.total), (1, 2));
    let add = cart.functions.iter().find(|f| f.name == "Add").unwrap();
    assert_eq!((add.line, add.hits), (Some(5), 3));
}

const JACOCO: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><!DOCTYPE report PUBLIC "-//JACOCO//DTD Report 1.1//EN" "report.dtd"><report name="shop"><sessioninfo id="x" start="1" dump="2"/><package name="com/acme"><class name="com/acme/Cart" sourcefilename="Cart.java"><method name="&lt;init&gt;" desc="()V" line="3"><counter type="METHOD" missed="0" covered="1"/></method><method name="add" desc="(I)V" line="7"><counter type="METHOD" missed="0" covered="1"/></method><method name="add" desc="(J)V" line="11"><counter type="METHOD" missed="1" covered="0"/></method></class><sourcefile name="Cart.java"><line nr="3" mi="0" ci="3" mb="0" cb="0"/><line nr="7" mi="0" ci="4" mb="1" cb="1"/><line nr="8" mi="0" ci="2" mb="0" cb="0"/><line nr="11" mi="4" ci="0" mb="0" cb="0"/></sourcefile></package></report>"#;

#[test]
fn jacoco_lines_branches_and_overloads() {
    assert_eq!(sniff(JACOCO), Some(Format::Jacoco));
    let report = parse(JACOCO.as_bytes()).unwrap();
    assert!(!report.exact_counts);
    let cart = &report.files[0];
    assert_eq!(cart.path, "com/acme/Cart.java");
    assert_eq!(cart.lines[&7].branches, Some((1, 2)));
    assert_eq!(cart.lines[&11].hits, 0);
    let t = cart.totals();
    assert_eq!((t.lines.covered, t.lines.total), (3, 4));
    assert_eq!((t.functions.covered, t.functions.total), (2, 3));
    assert!(
        cart.functions
            .iter()
            .any(|f| f.name == "Cart.add(J)V" && f.hits == 0)
    );
}

#[test]
fn entity_definitions_are_refused() {
    let text = r#"<?xml version="1.0"?>
<!DOCTYPE coverage [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]>
<coverage><packages><package><classes><class filename="&b;"/></classes></package></packages></coverage>"#;
    let err = parse(text.as_bytes()).unwrap_err();
    assert!(
        matches!(&err, CoverageError::Malformed { format: Format::Cobertura, reason } if reason.contains("entities")),
        "{err}"
    );
}

#[test]
fn malformed_and_unrecognised_reports_say_why() {
    assert_eq!(parse(b"hello\nworld\n"), Err(CoverageError::Unrecognised));
    assert_eq!(parse(&[0xff, 0xfe, 0x00]), Err(CoverageError::NotText));
    let broken = "<coverage><packages><package>";
    assert!(matches!(
        parse(broken.as_bytes()),
        Err(CoverageError::Malformed {
            format: Format::Cobertura,
            ..
        })
    ));
    let nested = "SF:a.rs\nDA:1,1\nSF:b.rs\n";
    let err = parse(nested.as_bytes()).unwrap_err();
    assert!(err.to_string().contains("end_of_record"), "{err}");
    let orphan = "TN:\nDA:1,1\n";
    assert!(parse(orphan.as_bytes()).is_err());
    // Unreadable records are counted, not guessed.
    let partly = "SF:a.rs\nDA:1,1\nDA:x,1\nDA:0,4\nend_of_record\n";
    let report = parse(partly.as_bytes()).unwrap();
    assert_eq!(report.files[0].lines.len(), 1);
    assert_eq!(report.dropped_records, 2);
}

#[test]
fn large_reports_are_bounded() {
    let huge = vec![b' '; MAX_REPORT_BYTES + 1];
    assert!(matches!(parse(&huge), Err(CoverageError::TooLarge { .. })));
    let mut text = String::new();
    for i in 0..MAX_FILES + 10 {
        text.push_str(&format!("SF:f{i}.rs\nDA:1,1\nend_of_record\n"));
    }
    // A dropped file seen again is not counted twice.
    text.push_str("SF:f20005.rs\nDA:2,1\nend_of_record\n");
    let report = parse(text.as_bytes()).unwrap();
    assert_eq!(report.files.len(), MAX_FILES);
    assert_eq!(report.dropped_files, 10);
}
