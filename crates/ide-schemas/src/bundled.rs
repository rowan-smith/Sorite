//! Schemas shipped with Sorite. Every third-party schema is an unmodified
//! upstream file (only minified: whitespace removed), recorded here with
//! where it came from, its licence and the SHA-256 of the downloaded
//! upstream bytes, so it can be re-verified and updated deliberately.
//! Third-party notices: `docs/docs/architecture/supporting-files.md`.

use std::sync::{Arc, OnceLock};

use serde_json::Value;

/// One bundled schema.
#[derive(Debug)]
pub struct Bundled {
    /// Short id used in settings (`[schemas] associations`).
    pub id: &'static str,
    pub name: &'static str,
    /// URLs this schema is known by (its `$id` and catalogue URLs); a
    /// document reference to one of them uses the bundled copy.
    pub urls: &'static [&'static str],
    /// File patterns (globs matched against the path from any folder, or
    /// the file name when they contain no `/`).
    pub file_match: &'static [&'static str],
    /// Where the file was downloaded from.
    pub source: &'static str,
    pub license: &'static str,
    /// SHA-256 of the upstream bytes before minifying; empty for Sorite's
    /// own schemas.
    pub upstream_sha256: &'static str,
    text: &'static str,
}

macro_rules! schema {
    ($id:literal, $name:literal, $file:literal, urls: [$($url:literal),*], files: [$($glob:literal),*], source: $source:literal, license: $license:expr, sha256: $sha:literal) => {
        Bundled {
            id: $id,
            name: $name,
            urls: &[$($url),*],
            file_match: &[$($glob),*],
            source: $source,
            license: $license,
            upstream_sha256: $sha,
            text: include_str!(concat!("../schemas/", $file)),
        }
    };
}

const SCHEMASTORE: &str = "Apache-2.0 (SchemaStore)";

/// Every bundled schema.
pub static BUNDLED: &[Bundled] = &[
    schema!("github-workflow", "GitHub Actions workflow", "github-workflow.json",
        urls: ["https://json.schemastore.org/github-workflow.json", "https://www.schemastore.org/github-workflow.json"],
        files: [".github/workflows/*.yml", ".github/workflows/*.yaml"],
        source: "https://www.schemastore.org/github-workflow.json", license: SCHEMASTORE,
        sha256: "dc7058e3ec7d8bd25530d63120544f2b0b8331c0ca34db0ec0850fe8e8aa5560"),
    schema!("github-action", "GitHub Action metadata", "github-action.json",
        urls: ["https://json.schemastore.org/github-action.json", "https://www.schemastore.org/github-action.json"],
        files: ["action.yml", "action.yaml"],
        source: "https://www.schemastore.org/github-action.json", license: SCHEMASTORE,
        sha256: "e090fca7c184d19acf5823b5e58a9a6c06f8eab447f8c754781dd00b0c8c6b6d"),
    schema!("dependabot", "Dependabot configuration", "dependabot-2.0.json",
        urls: ["https://json.schemastore.org/dependabot-2.0.json", "https://www.schemastore.org/dependabot-2.0.json"],
        files: [".github/dependabot.yml", ".github/dependabot.yaml"],
        source: "https://www.schemastore.org/dependabot-2.0.json", license: SCHEMASTORE,
        sha256: "891027089ecaeaf235ba78fa6ec255542a49465e6cb71ffb92606a2d9edbc1ea"),
    schema!("cargo", "Cargo manifest", "cargo.json",
        urls: ["https://json.schemastore.org/cargo.json", "https://www.schemastore.org/cargo.json"],
        files: ["Cargo.toml"],
        source: "https://www.schemastore.org/cargo.json", license: SCHEMASTORE,
        sha256: "1c6fe69729cb1dd2afb3602a4c91d82a6ed3b4800bf98119766dec1f7877105f"),
    schema!("cargo-config", "Cargo configuration", "cargo-config.json",
        urls: ["https://json.schemastore.org/cargo-config.json", "https://www.schemastore.org/cargo-config.json"],
        files: [".cargo/config.toml", ".cargo/config"],
        source: "https://www.schemastore.org/cargo-config.json", license: SCHEMASTORE,
        sha256: "e3c2fded07bbf9fe5e6a2acad579e939df0725651e5aa6a251e0dd64de146cab"),
    schema!("rust-toolchain", "Rust toolchain file", "rust-toolchain.json",
        urls: ["https://json.schemastore.org/rust-toolchain.json", "https://www.schemastore.org/rust-toolchain.json"],
        files: ["rust-toolchain.toml", "rust-toolchain"],
        source: "https://www.schemastore.org/rust-toolchain.json", license: SCHEMASTORE,
        sha256: "a0473ea84b12cf2508c061ff6977407aed8b63fb22d33e6e0c0a502265d0afc4"),
    schema!("pyproject", "Python pyproject.toml", "pyproject.json",
        urls: ["https://json.schemastore.org/pyproject.json", "https://www.schemastore.org/pyproject.json"],
        files: ["pyproject.toml"],
        source: "https://www.schemastore.org/pyproject.json", license: SCHEMASTORE,
        sha256: "5d6fed9733daa6feba52e53f4159288fb470ad526906456591e286ada2fdc61f"),
    schema!("package", "Node package.json", "package.json",
        urls: ["https://json.schemastore.org/package.json", "https://www.schemastore.org/package.json"],
        files: ["package.json"],
        source: "https://www.schemastore.org/package.json", license: SCHEMASTORE,
        sha256: "49b18d1292dff6b5ab88f083f6070ad9701deec69dacd2dee58571c6493c918c"),
    schema!("tsconfig", "TypeScript configuration", "tsconfig.json",
        urls: ["https://json.schemastore.org/tsconfig", "https://json.schemastore.org/tsconfig.json", "https://www.schemastore.org/tsconfig.json"],
        files: ["tsconfig.json", "tsconfig.*.json"],
        source: "https://www.schemastore.org/tsconfig.json", license: SCHEMASTORE,
        sha256: "71ad60f305bfc680085c45e4b2fe2bad01dd8a9994ac7eb55f10b53dc37209bc"),
    schema!("jsconfig", "JavaScript configuration", "jsconfig.json",
        urls: ["https://json.schemastore.org/jsconfig.json", "https://www.schemastore.org/jsconfig.json"],
        files: ["jsconfig.json", "jsconfig.*.json"],
        source: "https://www.schemastore.org/jsconfig.json", license: SCHEMASTORE,
        sha256: "586309622e0a5651303183e893f3bcee46192f27f0817ad78d0b2ae6e04c0e38"),
    schema!("global-json", ".NET global.json", "global.json",
        urls: ["https://json.schemastore.org/global.json", "https://www.schemastore.org/global.json"],
        files: ["global.json"],
        source: "https://www.schemastore.org/global.json", license: SCHEMASTORE,
        sha256: "7751ae6576aaef0b4dba6b74923ed78a1b5e69797d110c0d6c0ea8852d0a7657"),
    schema!("launchsettings", ".NET launchSettings.json", "launchsettings.json",
        urls: ["https://json.schemastore.org/launchsettings.json", "https://www.schemastore.org/launchsettings.json"],
        files: ["launchSettings.json"],
        source: "https://www.schemastore.org/launchsettings.json", license: SCHEMASTORE,
        sha256: "25ff44df05425c3bffc2337f32478527943c4f41400bc16c5bf7a8a895dce714"),
    schema!("appsettings", "ASP.NET Core appsettings.json", "appsettings.json",
        urls: ["https://json.schemastore.org/appsettings.json", "https://www.schemastore.org/appsettings.json"],
        files: ["appsettings.json", "appsettings.*.json"],
        source: "https://www.schemastore.org/appsettings.json", license: SCHEMASTORE,
        sha256: "b00c628403545f6a0e0da74685eef3902233334e007653247c24e273132706ea"),
    schema!("compose", "Docker Compose", "compose-spec.json",
        urls: ["https://raw.githubusercontent.com/compose-spec/compose-go/master/schema/compose-spec.json", "compose_spec.json"],
        files: ["docker-compose.yml", "docker-compose.yaml", "docker-compose.*.yml", "docker-compose.*.yaml", "compose.yml", "compose.yaml", "compose.*.yml", "compose.*.yaml"],
        source: "https://raw.githubusercontent.com/compose-spec/compose-go/master/schema/compose-spec.json", license: "Apache-2.0 (compose-spec/compose-go)",
        sha256: "49eb9a1e1de41315949f302f8e6221bb42acd6038977f7c0974e38596ec4cdf6"),
    schema!("cmake-presets", "CMake presets", "cmake-presets.json",
        urls: ["https://raw.githubusercontent.com/Kitware/CMake/master/Help/manual/presets/schema.json"],
        files: ["CMakePresets.json", "CMakeUserPresets.json"],
        source: "https://raw.githubusercontent.com/Kitware/CMake/master/Help/manual/presets/schema.json", license: "BSD-3-Clause (Kitware CMake)",
        sha256: "6e40460257ab71dcb905f8b48357dea593a7545f5b33e6d61642d21cc6789bfc"),
    schema!("vcpkg", "vcpkg manifest", "vcpkg.json",
        urls: ["https://raw.githubusercontent.com/microsoft/vcpkg-tool/main/docs/vcpkg.schema.json", "https://raw.githubusercontent.com/microsoft/vcpkg/master/scripts/vcpkg.schema.json"],
        files: ["vcpkg.json"],
        source: "https://raw.githubusercontent.com/microsoft/vcpkg-tool/main/docs/vcpkg.schema.json", license: "MIT (microsoft/vcpkg-tool)",
        sha256: "c22cf39b13dea4ff0c15b0caf5045704c55253c3cc58fbe8b43a23a15a5b1634"),
    schema!("clangd", "clangd configuration", "clangd.json",
        urls: ["https://json.schemastore.org/clangd.json", "https://www.schemastore.org/clangd.json"],
        files: [".clangd"],
        source: "https://www.schemastore.org/clangd.json", license: SCHEMASTORE,
        sha256: "52cd13cf824ee7a6e80da31dc0715eea83f84a3fe367f9f5142c45e7ea764c30"),
    schema!("kubernetes-service", "Kubernetes Service (v1.31)", "k8s-service-v1.json",
        urls: ["https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/v1.31.0-standalone-strict/service-v1.json"],
        files: [],
        source: "https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/v1.31.0-standalone-strict/service-v1.json", license: "Apache-2.0 (yannh/kubernetes-json-schema, from the Kubernetes OpenAPI)",
        sha256: "f489d6102675238b913898caf6fef6f472403950fc9e5895ef718f3c4f1c4351"),
    schema!("kubernetes-configmap", "Kubernetes ConfigMap (v1.31)", "k8s-configmap-v1.json",
        urls: ["https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/v1.31.0-standalone-strict/configmap-v1.json"],
        files: [],
        source: "https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/v1.31.0-standalone-strict/configmap-v1.json", license: "Apache-2.0 (yannh/kubernetes-json-schema, from the Kubernetes OpenAPI)",
        sha256: "e0eaddebd677c08aa092b2da2264d86ac4fc34eed112b9fac2945b3f00c1e9b1"),
    schema!("sorite-settings", "Sorite settings", "sorite-settings.json",
        urls: ["https://sorite.dev/schemas/settings.json"],
        files: [],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    // OpenAPI: the upstream 3.0 schema is reached only through Sorite's
    // selector, which checks a document against it only when its own
    // `openapi` field says 3.0.x, so 3.1 documents are never flagged by the
    // 3.0 rules (3.1's schema needs `$dynamicRef`, not supported yet).
    schema!("openapi-3.0", "OpenAPI 3.0", "openapi-3.0.json",
        urls: ["https://spec.openapis.org/oas/3.0/schema/2024-10-18"],
        files: [],
        source: "https://spec.openapis.org/oas/3.0/schema/2024-10-18", license: "Apache-2.0 (OpenAPI Initiative, OAI/OpenAPI-Specification)",
        sha256: "2385f5bbb8c37878daae73baeabe7f34b2f022a4a8c049329ee61f71796f039c"),
    schema!("openapi", "OpenAPI document", "sorite-openapi.json",
        urls: ["https://sorite.dev/schemas/openapi.json"],
        files: ["openapi.json", "openapi.yaml", "openapi.yml", "*.openapi.json", "*.openapi.yaml", "*.openapi.yml"],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("devcontainer", "Development container", "devcontainer.json",
        urls: ["https://sorite.dev/schemas/devcontainer.json"],
        files: ["devcontainer.json", ".devcontainer.json"],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("sorite-architecture", "Sorite boundary rules", "sorite-architecture.json",
        urls: ["https://sorite.dev/schemas/architecture.json"],
        files: [".sorite/architecture.toml"],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("sorite-extensions", "Sorite extension advice", "sorite-extensions.json",
        urls: ["https://sorite.dev/schemas/extensions.json"],
        files: [".sorite/extensions.toml"],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("sorite-extension", "Sorite extension manifest", "sorite-extension.json",
        urls: ["https://sorite.dev/schemas/extension.json"],
        files: ["extension.toml"],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
];

static PARSED: OnceLock<Vec<OnceLock<Arc<Value>>>> = OnceLock::new();

impl Bundled {
    /// The parsed schema (parsed once, on first use).
    pub fn value(&self) -> Arc<Value> {
        let index = BUNDLED
            .iter()
            .position(|b| std::ptr::eq(b, self))
            .expect("bundled");
        let slots = PARSED.get_or_init(|| BUNDLED.iter().map(|_| OnceLock::new()).collect());
        Arc::clone(slots[index].get_or_init(|| {
            Arc::new(
                serde_json::from_str(self.text).expect("bundled schemas are valid JSON (tested)"),
            )
        }))
    }

    /// The URL references resolve against.
    pub fn base_url(&self) -> &'static str {
        self.urls.first().copied().unwrap_or(self.id)
    }
}

/// A bundled schema by id or by one of its URLs.
pub fn find(reference: &str) -> Option<&'static Bundled> {
    let r = reference.trim().trim_end_matches('#');
    BUNDLED
        .iter()
        .find(|b| b.id == r || b.urls.iter().any(|u| u.trim_end_matches('#') == r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_schema_parses_and_is_recorded() {
        for b in BUNDLED {
            let v = b.value();
            assert!(v.is_object(), "{}", b.id);
            assert!(!b.license.is_empty() && !b.source.is_empty());
            if b.source != "Sorite" {
                assert_eq!(b.upstream_sha256.len(), 64, "{}", b.id);
            }
            assert!(std::ptr::eq(find(b.id).unwrap(), b));
            for url in b.urls {
                assert!(std::ptr::eq(find(url).unwrap(), b), "{url}");
            }
        }
        assert!(find("https://json.schemastore.org/cargo.json#").is_some());
        assert!(find("nothing").is_none());
    }
}
