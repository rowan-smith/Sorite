//! The ecosystems a build contains follow its Cargo features.

use super::bundled_providers;

#[test]
fn a_build_without_ecosystems_has_only_the_generic_markers() {
    let ids: Vec<String> = bundled_providers()
        .iter()
        .map(|p| p.id().owner().to_owned())
        .collect();
    let all = cfg!(all(
        feature = "rust",
        feature = "dotnet",
        feature = "python",
        feature = "java",
        feature = "javascript",
        feature = "cpp"
    ));
    let none = cfg!(not(any(
        feature = "rust",
        feature = "dotnet",
        feature = "python",
        feature = "java",
        feature = "javascript",
        feature = "cpp"
    )));
    if none {
        assert_eq!(ids, ["axiom.generic"]);
    }
    if all {
        for owner in [
            "axiom.rust",
            "axiom.csharp",
            "axiom.python",
            "axiom.java",
            "axiom.javascript",
            "axiom.cpp",
        ] {
            assert!(ids.iter().any(|o| o == owner), "{owner} missing: {ids:?}");
        }
    }
}
