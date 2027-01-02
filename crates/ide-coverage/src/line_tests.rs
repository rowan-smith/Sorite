//! Which tests ran each line, as a coverage run notes it beside its report.
//!
//! The standard formats have no place for it, so a language provider leaves
//! a small file of its own:
//!
//! ```json
//! {"version": 1, "whole": true,
//!  "tests": ["tests/test_cart.py::test_adds"],
//!  "files": {"/project/shop/cart.py": {"12": [0]}}}
//! ```
//!
//! `tests` has the ids that the project's tests provider gives its tests,
//! without cases. Lines start at 1. `whole` is false when something was
//! left out because there was too much.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{MAX_LINE, MAX_NAME};

/// The largest file read.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Most tests read.
pub const MAX_TESTS: usize = 100_000;
/// Most pairs of a line and a test read.
pub const MAX_PAIRS: usize = 1_000_000;

#[derive(Deserialize)]
struct Written {
    version: u32,
    #[serde(default)]
    whole: bool,
    tests: Vec<String>,
    files: BTreeMap<String, BTreeMap<u32, Vec<u32>>>,
}

/// Which tests ran which lines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineTests {
    pub tests: Vec<String>,
    /// By path as it was written: pairs of a line, from 1, and a place in
    /// `tests`, in order.
    pub files: BTreeMap<String, Vec<(u32, u32)>>,
    /// Whether nothing was left out.
    pub whole: bool,
}

/// Read the file. Its content comes from a program of the workspace, so
/// anything out of place refuses it.
pub fn parse(bytes: &[u8]) -> Result<LineTests, String> {
    if bytes.len() > MAX_BYTES {
        return Err("it is too large".into());
    }
    let written: Written = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if written.version != 1 {
        return Err(format!("its version {} is not known", written.version));
    }
    let count = written.tests.len();
    if count > MAX_TESTS || written.tests.iter().any(|t| t.len() > MAX_NAME) {
        return Err("it names too many tests, or too long ones".into());
    }
    let (mut files, mut pairs) = (BTreeMap::new(), 0);
    for (path, lines) in written.files {
        let mut ran = Vec::new();
        for (line, tests) in lines {
            pairs += tests.len();
            let known = |t: &u32| (*t as usize) < count;
            if line == 0 || line > MAX_LINE || pairs > MAX_PAIRS || !tests.iter().all(known) {
                return Err("its lines and tests do not fit together".into());
            }
            ran.extend(tests.into_iter().map(|t| (line, t)));
        }
        ran.sort_unstable();
        ran.dedup();
        files.insert(path, ran);
    }
    Ok(LineTests {
        tests: written.tests,
        files,
        whole: written.whole,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_in_order_and_refused_when_it_does_not_fit() {
        let read = |text: &str| parse(text.as_bytes());
        let good = r#"{"version":1,"whole":true,"tests":["a","b"],"files":{"/x.py":{"10":[1,0,1],"2":[1]}}}"#;
        let found = read(good).unwrap();
        assert_eq!(found.files["/x.py"], [(2, 1), (10, 0), (10, 1)]);
        assert!(found.whole);
        for bad in [
            "",
            "{}",
            &good.replace("\"version\":1", "\"version\":2"),
            &good.replace("[1]", "[2]"),
            &good.replace("\"2\"", "\"0\""),
            &good.replace("\"2\"", "\"99999999\""),
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
