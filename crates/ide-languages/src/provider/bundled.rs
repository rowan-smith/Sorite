//! Providers compiled into the IDE.
//!
//! The generic workspace-root marker and the list of bundled providers.
//! Each ecosystem's providers live in its own crate (`ide-lang-rust`,
//! `ide-lang-dotnet`, `ide-lang-python`, `ide-lang-java`, `ide-lang-javascript`, `ide-lang-cpp`, ADR
//! 0042), compiled in by a
//! Cargo feature; none of them runs a build tool, interpreter or project
//! script to discover anything.

use std::sync::Arc;

use super::{LanguageProvider, ProviderId, ProviderRole, RootMarker};
use ide_language_api::support::builtin_id;

/// The providers compiled into this build: the generic workspace-root
/// markers and each enabled ecosystem crate's providers.
#[cfg_attr(
    not(any(
        feature = "rust",
        feature = "dotnet",
        feature = "python",
        feature = "java",
        feature = "javascript",
        feature = "cpp",
        feature = "sql",
        feature = "regex",
        feature = "container-files"
    )),
    allow(unused_mut)
)]
pub fn bundled_providers() -> Vec<Arc<dyn LanguageProvider>> {
    let mut providers: Vec<Arc<dyn LanguageProvider>> = vec![Arc::new(MarkerOnly::new(
        "sorite.generic/workspace-root",
        GENERIC_MARKERS,
    ))];
    #[cfg(feature = "rust")]
    providers.extend(ide_lang_rust::providers());
    #[cfg(feature = "dotnet")]
    providers.extend(ide_lang_dotnet::providers());
    #[cfg(feature = "python")]
    providers.extend(ide_lang_python::providers());
    #[cfg(feature = "java")]
    providers.extend(ide_lang_java::providers());
    #[cfg(feature = "javascript")]
    providers.extend(ide_lang_javascript::providers());
    #[cfg(feature = "cpp")]
    providers.extend(ide_lang_cpp::providers());
    #[cfg(feature = "sql")]
    providers.extend(ide_lang_sql::providers());
    #[cfg(feature = "regex")]
    providers.extend(ide_lang_regex::providers());
    #[cfg(feature = "container-files")]
    providers.extend(ide_lang_container_files::providers());
    providers
}

/// Artifact inspectors of the enabled ecosystem crates, with the bundled
/// module that contributes each (Phase 3 021/022).
#[cfg_attr(
    not(any(
        feature = "dotnet",
        feature = "java",
        feature = "javascript",
        feature = "sql"
    )),
    allow(unused_mut)
)]
pub fn bundled_artifact_providers() -> Vec<(&'static str, Arc<dyn ide_artifacts::ArtifactProvider>)>
{
    let mut providers: Vec<(&'static str, Arc<dyn ide_artifacts::ArtifactProvider>)> = Vec::new();
    #[cfg(feature = "dotnet")]
    providers.extend(
        ide_lang_dotnet::artifact_providers()
            .into_iter()
            .map(|p| ("sorite.csharp", p)),
    );
    #[cfg(feature = "java")]
    providers.extend(
        ide_lang_java::artifact_providers()
            .into_iter()
            .map(|p| ("sorite.java", p)),
    );
    #[cfg(feature = "javascript")]
    providers.extend(
        ide_lang_javascript::artifact_providers()
            .into_iter()
            .map(|p| ("sorite.javascript", p)),
    );
    #[cfg(feature = "sql")]
    providers.extend(
        ide_lang_sql::artifact_providers()
            .into_iter()
            .map(|p| ("sorite.sql", p)),
    );
    providers
}

/// Listing providers of the bundled language modules (Phase 3 025), with
/// the module that contributes each.
pub fn bundled_listing_providers() -> Vec<(&'static str, Arc<dyn ide_artifacts::ListingProvider>)> {
    #[allow(unused_mut)]
    let mut providers: Vec<(&'static str, Arc<dyn ide_artifacts::ListingProvider>)> = Vec::new();
    #[cfg(feature = "python")]
    providers.extend(
        ide_lang_python::listing_providers()
            .into_iter()
            .map(|p| ("sorite.python", p)),
    );
    providers
}

const GENERIC_MARKERS: &[RootMarker] = &[
    RootMarker::File(".git"),
    RootMarker::File("package.json"),
    RootMarker::File("tsconfig.json"),
    RootMarker::File("go.mod"),
];

/// Contributes root markers only (no projects).
#[derive(Debug)]
struct MarkerOnly {
    id: ProviderId,
    markers: &'static [RootMarker],
}

impl MarkerOnly {
    fn new(text: &str, markers: &'static [RootMarker]) -> Self {
        Self {
            id: builtin_id(text),
            markers,
        }
    }
}

impl LanguageProvider for MarkerOnly {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[]
    }
    fn root_markers(&self) -> &[RootMarker] {
        self.markers
    }
}

/// The generic template (`sorite.templates/basic`): an empty project
/// with a README, for any language.
static BASIC_TEMPLATES: ide_language_api::project_templates::StaticTemplates =
    ide_language_api::project_templates::StaticTemplates {
        id: "basic",
        label: "General",
        templates: &[ide_language_api::project_templates::StaticTemplate {
            id: "empty",
            name: "Empty project",
            description: "A folder with a README.",
            languages: &[],
            files: &[("README.md", "# {{name}}\n")],
            open: Some("README.md"),
        }],
    };

/// The project template providers compiled into this build (Phase 3 035):
/// the generic one and each enabled ecosystem crate's.
pub fn bundled_template_providers() -> Vec<ide_language_api::project_templates::Registration> {
    use ide_language_api::project_templates::{BUILT_IN_EXTENSION, Registration};
    #[cfg_attr(
        not(any(
            feature = "rust",
            feature = "dotnet",
            feature = "python",
            feature = "javascript"
        )),
        allow(unused_mut)
    )]
    let mut out = vec![Registration::built_in(
        BUILT_IN_EXTENSION,
        Arc::new(&BASIC_TEMPLATES),
    )];
    #[cfg(feature = "rust")]
    out.push(Registration::built_in(
        "sorite.rust",
        Arc::new(&ide_lang_rust::templates::TEMPLATES),
    ));
    #[cfg(feature = "rust")]
    out.push(Registration::built_in(
        "sorite.rust",
        Arc::new(&ide_lang_rust::templates::GENERATORS),
    ));
    #[cfg(feature = "dotnet")]
    out.push(Registration::built_in(
        "sorite.dotnet",
        Arc::new(&ide_lang_dotnet::templates::GENERATORS),
    ));
    #[cfg(feature = "python")]
    out.push(Registration::built_in(
        "sorite.python",
        Arc::new(&ide_lang_python::templates::TEMPLATES),
    ));
    #[cfg(feature = "javascript")]
    out.push(Registration::built_in(
        "sorite.javascript",
        Arc::new(&ide_lang_javascript::templates::TEMPLATES),
    ));
    out
}
