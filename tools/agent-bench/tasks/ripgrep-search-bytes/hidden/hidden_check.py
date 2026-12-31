"""The new name everywhere, the old one nowhere, and the same results."""

import re
import subprocess
from pathlib import Path

for source in Path("crates").rglob("*.rs"):
    assert not re.search(r"\bsearch_slice\b", source.read_text()), f"{source} still names search_slice"
probe = Path("crates/searcher/tests/hidden_check.rs")
probe.parent.mkdir(exist_ok=True)
probe.write_text("""
use grep_regex::RegexMatcher;
use grep_searcher::{Searcher, sinks::UTF8};

#[test]
fn the_new_name_searches() {
    let mut found = vec![];
    let matcher = RegexMatcher::new("b.").unwrap();
    Searcher::new()
        .search_bytes(&matcher, b"a\\nbc\\nd\\nbe\\n", UTF8(|n, line| {
            found.push((n, line.to_owned()));
            Ok(true)
        }))
        .unwrap();
    assert_eq!(found, [(2, "bc\\n".to_owned()), (4, "be\\n".to_owned())]);
}
""")
try:
    subprocess.run(["cargo", "test", "--offline", "-q", "-p", "grep-searcher", "--test", "hidden_check"], check=True)
finally:
    # The project's own tests run after this, without it.
    probe.unlink()
# Examples and documentation use it too, in every crate. Benchmarks need a nightly compiler;
# the search for the old name covers them.
subprocess.run(["cargo", "check", "--offline", "-q", "--workspace", "--lib", "--bins", "--tests", "--examples"], check=True)
subprocess.run(["cargo", "test", "--offline", "-q", "--doc", "-p", "grep-searcher", "-p", "grep-printer"], check=True)
