//! Toolchain probes of the bundled ecosystems: data for the shared
//! `ide-toolchains` service, which knows no ecosystem. Each file says
//! where an ecosystem's SDKs, runtimes, compilers, language servers and
//! debug adapters live on each system. Ecosystems with their own crate
//! (ADR 0042) carry their file; the native debuggers shared by Rust, C
//! and C++ stay here.

use std::sync::OnceLock;

use ide_toolchains::Probes;

/// `(ecosystem, probe file)`.
pub const PROBE_FILES: &[(&str, &str)] = &[
    #[cfg(feature = "rust")]
    ("rust", ide_lang_rust::PROBES),
    #[cfg(feature = "python")]
    ("python", ide_lang_python::PROBES),
    #[cfg(feature = "dotnet")]
    ("dotnet", ide_lang_dotnet::PROBES),
    #[cfg(feature = "java")]
    ("java", ide_lang_java::PROBES),
    #[cfg(feature = "javascript")]
    ("javascript", ide_lang_javascript::PROBES),
    #[cfg(feature = "cpp")]
    ("cpp", ide_lang_cpp::PROBES),
    ("native-debug", include_str!("toolchains/native-debug.toml")),
];

/// The parsed probes (a file that does not parse is logged and left out;
/// a test keeps them all valid).
pub fn toolchain_probes() -> &'static [Probes] {
    static PROBES: OnceLock<Vec<Probes>> = OnceLock::new();
    PROBES.get_or_init(|| {
        PROBE_FILES
            .iter()
            .filter_map(|(name, text)| match Probes::parse(text) {
                Ok(p) => Some(p),
                Err(e) => {
                    log::error!("toolchain probes {name}: {e}");
                    None
                }
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_probe_file_parses_and_names_its_ecosystem() {
        for (name, text) in PROBE_FILES {
            let p = Probes::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(p.ecosystem(), *name);
        }
        assert_eq!(toolchain_probes().len(), PROBE_FILES.len());
    }
}
