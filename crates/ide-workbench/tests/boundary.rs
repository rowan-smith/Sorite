//! No file system, process or path-separator use in the workbench crate
//! outside the listed exceptions (NF-008).

use ide_workbench::lint::{Allowed, check};

const ALLOWED: &[Allowed] = &[];

#[test]
fn the_workbench_model_reaches_files_only_through_the_core() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // `lint.rs` is the check itself.
    let mut problems = check(&src, &["lint.rs"], ALLOWED);
    problems.extend(check(
        &src.join("model"),
        &[],
        &[Allowed {
            file: "resources.rs",
            token: ", '\\\\']",
            reason: "the one place that knows how targets spell paths",
            removed_by: "never: this is the designated place",
        }],
    ));
    assert!(problems.is_empty(), "{problems:#?}");
}
