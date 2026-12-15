//! Rust project templates (Phase 3 035): plain files, nothing is run.

use ide_language_api::project_templates::{StaticTemplate, StaticTemplates};

/// The Rust template provider (`sorite.rust/project`).
pub static TEMPLATES: StaticTemplates = StaticTemplates {
    id: "project",
    label: "Rust",
    templates: &[
        StaticTemplate {
            id: "binary",
            name: "Rust application",
            description: "A Cargo package with a main function.",
            languages: &["rust"],
            files: &[
                (
                    "Cargo.toml",
                    "[package]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
                ),
                (
                    "src/main.rs",
                    "fn main() {\n    println!(\"Hello, world!\");\n}\n",
                ),
                (".gitignore", "/target\n"),
            ],
            open: Some("src/main.rs"),
        },
        StaticTemplate {
            id: "library",
            name: "Rust library",
            description: "A Cargo library package with a test.",
            languages: &["rust"],
            files: &[
                (
                    "Cargo.toml",
                    "[package]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
                ),
                (
                    "src/lib.rs",
                    "pub fn add(left: u64, right: u64) -> u64 {\n    left + right\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn it_works() {\n        assert_eq!(add(2, 2), 4);\n    }\n}\n",
                ),
                (".gitignore", "/target\n"),
            ],
            open: Some("src/lib.rs"),
        },
    ],
};

/// Cargo's own generator (`sorite.rust/cargo-new`, Phase 3 035
/// amendment): `cargo new`, offline, without a version control folder.
pub static GENERATORS: ide_language_api::project_templates::ToolTemplates =
    ide_language_api::project_templates::ToolTemplates {
        id: "cargo-new",
        label: "Cargo",
        templates: &[
            ide_language_api::project_templates::ToolTemplate {
                id: "binary",
                name: "Rust application (cargo new)",
                description: "Cargo's own application layout, made by `cargo new`.",
                languages: &["rust"],
                program: "cargo",
                args: &[
                    "new",
                    "--bin",
                    "--vcs",
                    "none",
                    "--offline",
                    "--quiet",
                    "{{name}}",
                ],
                env: &[("CARGO_NET_OFFLINE", "true"), ("CARGO_TERM_COLOR", "never")],
                open: Some("src/main.rs"),
                disclosure: &[
                    "Runs your Cargo (`cargo new`), which writes Cargo.toml and src/main.rs.",
                    "Offline: nothing is downloaded or installed, and no build or dependency resolution runs.",
                    "Your Cargo configuration applies (for example `cargo-new` defaults).",
                ],
            },
            ide_language_api::project_templates::ToolTemplate {
                id: "library",
                name: "Rust library (cargo new --lib)",
                description: "Cargo's own library layout, made by `cargo new --lib`.",
                languages: &["rust"],
                program: "cargo",
                args: &[
                    "new",
                    "--lib",
                    "--vcs",
                    "none",
                    "--offline",
                    "--quiet",
                    "{{name}}",
                ],
                env: &[("CARGO_NET_OFFLINE", "true"), ("CARGO_TERM_COLOR", "never")],
                open: Some("src/lib.rs"),
                disclosure: &[
                    "Runs your Cargo (`cargo new --lib`), which writes Cargo.toml and src/lib.rs.",
                    "Offline: nothing is downloaded or installed, and no build or dependency resolution runs.",
                    "Your Cargo configuration applies (for example `cargo-new` defaults).",
                ],
            },
        ],
    };
