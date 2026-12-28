use std::io::BufReader;

use serde_json::json;

use super::*;

fn read(bytes: &[u8]) -> io::Result<Option<Vec<u8>>> {
    receive(&mut BufReader::with_capacity(7, bytes), MAX_MESSAGE)
}

#[test]
fn messages_come_back_as_they_were_sent() {
    let call = ToExtension::Call {
        id: 1,
        name: "count".into(),
        input: json!({"path": "ä.rs"}),
        deadline_ms: 5,
    };
    let mut wire = Vec::new();
    send(&mut wire, &call).unwrap();
    send(&mut wire, &call).unwrap();
    let mut from = BufReader::new(wire.as_slice());
    for _ in 0..2 {
        let body = receive(&mut from, MAX_MESSAGE).unwrap().unwrap();
        assert_eq!(serde_json::from_slice::<ToExtension>(&body).unwrap(), call);
    }
    assert_eq!(receive(&mut from, MAX_MESSAGE).unwrap(), None);
}

#[test]
fn a_frame_is_one_length_and_that_many_bytes() {
    assert_eq!(read(b"").unwrap(), None);
    assert_eq!(
        read(b"Content-Length: 2\r\n\r\nab").unwrap().unwrap(),
        b"ab"
    );
    for bad in [
        &b"Content-Length: 2\r\n\r\na"[..],
        b"Content-Length: 2\r\n",
        b"Content-Length: -2\r\n\r\nab",
        b"Content-Length: +2\r\n\r\nab",
        b"Content-Length: 2\r\nContent-Length: 3\r\n\r\nabc",
        b"Content-Length: 99999999999999999999999\r\n\r\n",
        b"Content-Length: 1048577\r\n\r\n",
        b"Content-Type: x\r\n\r\n",
        b"\r\n\r\n",
        b"{}",
    ] {
        assert!(read(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
    }
    // A header without an end is not read for ever.
    assert!(read(&vec![b'x'; 1 << 20]).is_err());
}

#[test]
fn a_message_that_is_too_long_is_not_sent() {
    let long = FromExtension::Log {
        line: "x".repeat(MAX_MESSAGE),
    };
    let mut wire = Vec::new();
    assert!(send(&mut wire, &long).is_err());
    assert!(wire.is_empty());
}

#[test]
fn unknown_things_are_refused() {
    for unknown in [
        json!({"type": "ask", "id": 1, "ask": {"what": "run", "command": "x"}}),
        json!({"type": "ask", "id": 1, "ask": {"what": "projects"}, "also": 1}),
        json!({"type": "answer", "id": 1, "result": {"Ok": {"answer": "page"}}}),
    ] {
        assert!(serde_json::from_value::<FromExtension>(unknown).is_err());
    }
}

#[test]
fn an_older_minor_version_is_served_and_no_other_major_one() {
    let has = Version { major: 2, minor: 3 };
    assert!(has.serves(Version { major: 2, minor: 0 }));
    assert!(has.serves(has));
    assert!(!has.serves(Version { major: 2, minor: 4 }));
    assert!(!has.serves(Version { major: 1, minor: 0 }));
    assert!(!has.serves(Version { major: 3, minor: 0 }));
}

#[test]
fn too_many_items_are_cut_and_said() {
    let item = Item {
        text: "x".into(),
        path: None,
        line: None,
    };
    let many = Answer::Items {
        items: vec![item; MAX_ITEMS + 1],
        cut: false,
    };
    match many.bounded() {
        Answer::Items { items, cut } => {
            assert_eq!(items.len(), MAX_ITEMS);
            assert!(cut);
        }
        other => panic!("{other:?}"),
    }
}
