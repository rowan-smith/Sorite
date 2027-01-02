//! Schemas shipped with Sorite. Every third-party schema is an unmodified
//! upstream file (only minified: whitespace removed), recorded here with
//! where it came from, its licence and the SHA-256 of the downloaded
//! upstream bytes, so it can be re-verified and updated deliberately.
//! Third-party notices: `docs/docs/architecture/supporting-files.md`.

use std::sync::{Arc, OnceLock};

use ide_languages::structured::schema::{SchemaDoc, join_url};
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
const OPENAPI: &str = "Apache-2.0 (OpenAPI Initiative, OAI/OpenAPI-Specification)";
const JSON_SCHEMA: &str = "BSD-3-Clause (JSON Schema Specification Authors)";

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
    // OpenAPI: a document is checked by the version that it says it has
    // (`associate.rs`). For 3.1 and 3.2, Sorite's selector takes the schema
    // that also checks Schema Objects, unless the document names a dialect
    // of its own for them.
    schema!("openapi-3.0", "OpenAPI 3.0", "openapi-3.0.json",
        urls: ["https://spec.openapis.org/oas/3.0/schema/2024-10-18"],
        files: [],
        source: "https://spec.openapis.org/oas/3.0/schema/2024-10-18", license: OPENAPI,
        sha256: "2385f5bbb8c37878daae73baeabe7f34b2f022a4a8c049329ee61f71796f039c"),
    schema!("openapi-3.1", "OpenAPI 3.1", "sorite-openapi-3.1.json",
        urls: ["https://sorite.dev/schemas/openapi-3.1.json"], files: [],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("openapi-3.1-schema", "OpenAPI 3.1 (schema)", "openapi-3.1-schema.json",
        urls: ["https://spec.openapis.org/oas/3.1/schema/2025-11-23"], files: [],
        source: "https://spec.openapis.org/oas/3.1/schema/2025-11-23", license: OPENAPI,
        sha256: "1b8ccc6e34234b17536f2dd0eb3597142a32bd108438cd42471a5fca4c1a07ef"),
    schema!("openapi-3.1-schema-base", "OpenAPI 3.1 (schema-base)", "openapi-3.1-schema-base.json",
        urls: ["https://spec.openapis.org/oas/3.1/schema-base/2025-11-23"], files: [],
        source: "https://spec.openapis.org/oas/3.1/schema-base/2025-11-23", license: OPENAPI,
        sha256: "ab0bde84a429f43f280624f645a19d05c90b626e63862d7278074a465a20ff54"),
    schema!("openapi-3.1-dialect", "OpenAPI 3.1 (dialect)", "openapi-3.1-dialect.json",
        urls: ["https://spec.openapis.org/oas/3.1/dialect/2024-11-10"], files: [],
        source: "https://spec.openapis.org/oas/3.1/dialect/2024-11-10", license: OPENAPI,
        sha256: "647f32dfff64949d5020a28ecd1af4ffeffb1e9c695f861a52255a8004e07460"),
    schema!("openapi-3.1-meta", "OpenAPI 3.1 (meta)", "openapi-3.1-meta.json",
        urls: ["https://spec.openapis.org/oas/3.1/meta/2024-11-10"], files: [],
        source: "https://spec.openapis.org/oas/3.1/meta/2024-11-10", license: OPENAPI,
        sha256: "80706a9a404affedbf84ac4dc1328c9ce0d2a00804cdfc4d95c0ddd0053121dd"),
    schema!("openapi-3.2", "OpenAPI 3.2", "sorite-openapi-3.2.json",
        urls: ["https://sorite.dev/schemas/openapi-3.2.json"], files: [],
        source: "Sorite", license: "Sorite's licence", sha256: ""),
    schema!("openapi-3.2-schema", "OpenAPI 3.2 (schema)", "openapi-3.2-schema.json",
        urls: ["https://spec.openapis.org/oas/3.2/schema/2025-11-23"], files: [],
        source: "https://spec.openapis.org/oas/3.2/schema/2025-11-23", license: OPENAPI,
        sha256: "7d48f01f37eeae4799041b371ad5f533f9f533fd2b0caa1011a8ba27c5b48b70"),
    schema!("openapi-3.2-schema-base", "OpenAPI 3.2 (schema-base)", "openapi-3.2-schema-base.json",
        urls: ["https://spec.openapis.org/oas/3.2/schema-base/2025-11-23"], files: [],
        source: "https://spec.openapis.org/oas/3.2/schema-base/2025-11-23", license: OPENAPI,
        sha256: "423daa88e2285fa343856c08502fe63fd8aa3674cd5b4ef88746ba6f82647af3"),
    schema!("openapi-3.2-dialect", "OpenAPI 3.2 (dialect)", "openapi-3.2-dialect.json",
        urls: ["https://spec.openapis.org/oas/3.2/dialect/2025-09-17"], files: [],
        source: "https://spec.openapis.org/oas/3.2/dialect/2025-09-17", license: OPENAPI,
        sha256: "4e2c989f3d1e6489d41bc1ca4ade11743278c612b82fba9144c6116c79f1c273"),
    schema!("openapi-3.2-meta", "OpenAPI 3.2 (meta)", "openapi-3.2-meta.json",
        urls: ["https://spec.openapis.org/oas/3.2/meta/2025-09-17"], files: [],
        source: "https://spec.openapis.org/oas/3.2/meta/2025-09-17", license: OPENAPI,
        sha256: "a1959c0aa1f9a7ce58f2b75699be5bc5187c8a25901fe04a227f1d9419ba4e9c"),
    schema!("json-schema-draft-04", "JSON Schema Draft 4", "json-schema-draft-04.json",
        urls: ["http://json-schema.org/draft-04/schema", "https://json-schema.org/draft-04/schema"], files: [],
        source: "https://json-schema.org/draft-04/schema", license: JSON_SCHEMA,
        sha256: "e1489d0b4755f02793302591d3fcb8f07b6893a82a94f24895f8e4edf11b82e2"),
    schema!("json-schema-draft-06", "JSON Schema Draft 6", "json-schema-draft-06.json",
        urls: ["http://json-schema.org/draft-06/schema", "https://json-schema.org/draft-06/schema"], files: [],
        source: "https://json-schema.org/draft-06/schema", license: JSON_SCHEMA,
        sha256: "0064e880ba214bff1cee511e678fbe48c9826dd359e91e2423fc36de67b2ebe1"),
    schema!("json-schema-draft-07", "JSON Schema Draft 7", "json-schema-draft-07.json",
        urls: ["http://json-schema.org/draft-07/schema", "https://json-schema.org/draft-07/schema"], files: [],
        source: "https://json-schema.org/draft-07/schema", license: JSON_SCHEMA,
        sha256: "692e1d165e47afcb5f11b2ce1c639635ffa834035d6ecb6bcf3087481dae8404"),
    schema!("json-schema-2019-09", "JSON Schema 2019-09", "json-schema-2019-09-schema.json",
        urls: ["https://json-schema.org/draft/2019-09/schema"], files: [],
        source: "https://json-schema.org/draft/2019-09/schema", license: JSON_SCHEMA,
        sha256: "7b761b3e121f0a0ca1ea2a0b8e2cc856bcf801604b8268d71bacaa202bc0c13b"),
    schema!("json-schema-2019-09-core", "JSON Schema 2019-09 (core)", "json-schema-2019-09-core.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/core"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/core", license: JSON_SCHEMA,
        sha256: "a6751523406d9ca767032ae97eb1c00c2de6d3cac9fc7d619babb460131cc1cb"),
    schema!("json-schema-2019-09-applicator", "JSON Schema 2019-09 (applicator)", "json-schema-2019-09-applicator.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/applicator"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/applicator", license: JSON_SCHEMA,
        sha256: "6b5f4e2fbc326d63cef6f6a3fa53bbfd3da39323116bc2eee866d716afc0e52c"),
    schema!("json-schema-2019-09-validation", "JSON Schema 2019-09 (validation)", "json-schema-2019-09-validation.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/validation"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/validation", license: JSON_SCHEMA,
        sha256: "c83c5121d0afd313846002429cd16b08ab77be022f423c70f0cfb64adc1069b7"),
    schema!("json-schema-2019-09-meta-data", "JSON Schema 2019-09 (meta-data)", "json-schema-2019-09-meta-data.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/meta-data"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/meta-data", license: JSON_SCHEMA,
        sha256: "ebcce1cded976590c75b4e5ee18ac471ffd8d21575a41d3ba05f59946fcbb5ce"),
    schema!("json-schema-2019-09-format", "JSON Schema 2019-09 (format)", "json-schema-2019-09-format.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/format"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/format", license: JSON_SCHEMA,
        sha256: "a53cf235aab26c7639e70e94656136b20bcc364379c6a129cc06377982f91e96"),
    schema!("json-schema-2019-09-content", "JSON Schema 2019-09 (content)", "json-schema-2019-09-content.json",
        urls: ["https://json-schema.org/draft/2019-09/meta/content"], files: [],
        source: "https://json-schema.org/draft/2019-09/meta/content", license: JSON_SCHEMA,
        sha256: "9054737ada8e2ffbd9c9487ea406a86af8b57dcfd269543f04aba782936e3385"),
    schema!("json-schema-2020-12", "JSON Schema 2020-12", "json-schema-2020-12-schema.json",
        urls: ["https://json-schema.org/draft/2020-12/schema"], files: [],
        source: "https://json-schema.org/draft/2020-12/schema", license: JSON_SCHEMA,
        sha256: "41da76f5afb7ce062d248f762463a92f7ca47e4e0f905b224ba6afeef91ded0f"),
    schema!("json-schema-2020-12-core", "JSON Schema 2020-12 (core)", "json-schema-2020-12-core.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/core"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/core", license: JSON_SCHEMA,
        sha256: "21f79d143fab1f180245c331e5657057045b36794d41fe151e6e4fed65035299"),
    schema!("json-schema-2020-12-applicator", "JSON Schema 2020-12 (applicator)", "json-schema-2020-12-applicator.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/applicator"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/applicator", license: JSON_SCHEMA,
        sha256: "bf273b26f9f735b93ece78f2b61b36676e1d122ce78ab37ad5a2e45dfa1ca2b1"),
    schema!("json-schema-2020-12-unevaluated", "JSON Schema 2020-12 (unevaluated)", "json-schema-2020-12-unevaluated.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/unevaluated"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/unevaluated", license: JSON_SCHEMA,
        sha256: "fc99f32188da41689a9382af174dd42e8b255e4374965c157b8286556b4ab2bc"),
    schema!("json-schema-2020-12-validation", "JSON Schema 2020-12 (validation)", "json-schema-2020-12-validation.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/validation"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/validation", license: JSON_SCHEMA,
        sha256: "e921c5b79264d3689af01c1af1ffdf692e09f1c45df90a0f08eb7288c9acdeab"),
    schema!("json-schema-2020-12-meta-data", "JSON Schema 2020-12 (meta-data)", "json-schema-2020-12-meta-data.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/meta-data"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/meta-data", license: JSON_SCHEMA,
        sha256: "c664d438a84d58889c8edecd248ce2f945a4bc0e3b087323b11303dc136abfbe"),
    schema!("json-schema-2020-12-format-annotation", "JSON Schema 2020-12 (format-annotation)", "json-schema-2020-12-format-annotation.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/format-annotation"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/format-annotation", license: JSON_SCHEMA,
        sha256: "5c79404f831dd905c0f40fefac7c6f3e51bf3729b4a876a5c2020178d97f3bcc"),
    schema!("json-schema-2020-12-content", "JSON Schema 2020-12 (content)", "json-schema-2020-12-content.json",
        urls: ["https://json-schema.org/draft/2020-12/meta/content"], files: [],
        source: "https://json-schema.org/draft/2020-12/meta/content", license: JSON_SCHEMA,
        sha256: "a10456605b2b5bb12a1b4dcfc0300f02f54d3e8bb3646bed7724583866627682"),
    // A file with the name of an OpenAPI document and no version yet.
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

/// The built-in schemas that `root`, known as `base`, names by address,
/// and those that they name (the schema of OpenAPI 3.1 takes the one of
/// JSON Schema, which is in eight parts). Built-in only: nothing is
/// downloaded for them.
pub fn companions(base: &str, root: &Value) -> Vec<SchemaDoc> {
    let mut others: Vec<SchemaDoc> = Vec::new();
    let mut next = 0;
    let add = |base: &str, root: &Value, others: &mut Vec<SchemaDoc>| {
        for r in schema_refs(root) {
            let absolute = join_url(base, &r);
            let absolute = absolute.split('#').next().unwrap_or("").to_owned();
            if absolute.is_empty()
                || absolute == base
                || others.len() >= MAX_BUILT_IN_REFS
                || others.iter().any(|d| d.id == absolute)
            {
                continue;
            }
            if let Some(other) = find(&absolute) {
                others.push(SchemaDoc {
                    id: absolute,
                    root: other.value(),
                });
            }
        }
    };
    add(base, root, &mut others);
    while let Some(doc) = others.get(next).cloned() {
        add(&doc.id, &doc.root, &mut others);
        next += 1;
    }
    others
}

/// Most built-in schemas taken for one document.
const MAX_BUILT_IN_REFS: usize = 32;

/// `$ref` values that point to other documents (bounded walk).
pub fn schema_refs(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![value];
    let mut steps = 0;
    while let Some(v) = stack.pop() {
        steps += 1;
        if steps > 200_000 || out.len() > 64 {
            break;
        }
        match v {
            Value::Object(map) => {
                if let Some(Value::String(r)) = map.get("$ref")
                    && !r.starts_with('#')
                    && !out.contains(r)
                {
                    out.push(r.clone());
                }
                stack.extend(map.values());
            }
            Value::Array(list) => stack.extend(list),
            _ => {}
        }
    }
    out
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
