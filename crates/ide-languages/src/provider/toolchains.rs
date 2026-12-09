//! Toolchain probes of the bundled ecosystems: data for the shared
//! `ide-toolchains` service, which knows no ecosystem. Each file says
//! where an ecosystem's SDKs, runtimes, compilers, language servers and
//! debug adapters live on each system. Phase 3 task 013D moves each file
//! into its ecosystem crate (ADR 0042).

use std::sync::OnceLock;

use ide_toolchains::Probes;

/// `(ecosystem, probe file)`.
pub const PROBE_FILES: &[(&str, &str)] = &[
    ("rust", include_str!("toolchains/rust.toml")),
    ("python", include_str!("toolchains/python.toml")),
    ("dotnet", include_str!("toolchains/dotnet.toml")),
    ("javascript", include_str!("toolchains/javascript.toml")),
    ("java", include_str!("toolchains/java.toml")),
    ("cpp", include_str!("toolchains/cpp.toml")),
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
