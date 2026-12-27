//! The C and C++ ecosystem (ADR 0042): CMake projects (listfiles read
//! statically, presets, and the CMake File API codemodel a configure
//! writes), Meson projects (build files and `meson setup` introspection),
//! explicit Makefile targets and standalone sources; compile databases;
//! GCC, Clang and MSVC selection through the shared toolchain service;
//! clangd; configure, build, test and run tasks whose output becomes
//! compiler problems, sanitizer reports and test results; LLDB (lldb-dap)
//! and GDB (`gdb -i=dap`) launch plans.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `cpp` feature is on. Discovery
//! never runs CMake, Meson, Make or a compiler: what can only be known by
//! evaluating the build is shown as unresolved until a configure has
//! written it. The Tree-sitter grammars live in `ide-languages`, because
//! the syntax service highlights C and C++ (and Markdown fences) before
//! any provider is active.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};

mod database;
mod debug;
mod dependencies;
mod inspections;
pub mod literals;
mod model;
mod msvc;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
mod refactorings;
pub mod relations;
mod requirements;
mod tasks;
mod testing;

pub use requirements::{REQUIREMENT_FILES, read_manifests};

/// Where compilers, build tools, clangd and the formatters live (data
/// for the shared toolchain service). LLDB and GDB are in the shared
/// `native-debug` probes.
pub const PROBES: &str = include_str!("probes.toml");

/// clangd (Apache-2.0 with LLVM exception), installed by the user. It
/// finds `compile_commands.json` in the source folder's parents and their
/// `build/` folder, which the Debug configure writes. `--clang-tidy` runs
/// the checks a project's `.clang-tidy` enables; their fixes are code
/// actions the person reviews. clangd writes its background index to
/// `.cache/clangd` in the project.
pub fn clangd() -> ServerConfig {
    ServerConfig::new(
        "clangd",
        "clangd",
        &["--background-index", "--clang-tidy", "--log=error"],
    )
    // While the background index runs, clangd answers cross-file
    // requests from the part indexed so far; it reports the run as the
    // work-done progress "indexing" (contract 3.29). clangd 22 finds the
    // compile database only when a file opens, and begins that progress
    // only then, so it is not ready until one run has ended: a cached
    // index still reports a short run, and without a compile database
    // there is no project index and no run (P4-034 checkpoint). A further
    // database is read when its first file opens, and with 20,000 entries
    // clangd answered for 0.2 s before it began that run (P4H-004).
    .ready_when(ide_language_api::ServerReadiness::Progress {
        titles: vec!["indexing".into()],
        first: true,
        project: Some(ide_language_api::ProjectOf(database::of)),
    })
}

/// The C and C++ providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::CppProjects::new()),
        Arc::new(providers::CppToolchain::new()),
        Arc::new(providers::Clangd::new()),
        Arc::new(tasks::CppTasks::new()),
        Arc::new(debug::NativeDebug::new()),
        Arc::new(predict::CppPrediction::new()),
        Arc::new(dependencies::NativeDependencies::new()),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.cpp/literals",
            Arc::new(literals::CppLiterals),
        )),
    ]
}

/// Largest build file read.
const MAX_FILE_READ: u64 = 1024 * 1024;

fn read_small(path: &std::path::Path) -> Option<String> {
    ide_language_api::support::read_small_file(path, MAX_FILE_READ)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_probes_parse() {
        let probes = ide_toolchains::Probes::parse(super::PROBES).unwrap();
        assert_eq!(probes.ecosystem(), "cpp");
    }

    #[test]
    fn clangd_speaks_stdio_with_tidy() {
        let server = super::clangd();
        assert!(server.args.iter().any(|a| a == "--clang-tidy"));
        assert!(server.runtimes.is_empty());
    }
}
