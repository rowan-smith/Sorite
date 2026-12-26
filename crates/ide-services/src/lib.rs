//! The first-party service providers compiled into this build (ADR 0069),
//! as `ide-languages` does for languages. The core embeds what is listed
//! here and names no product.

use std::sync::Arc;

use ide_contracts::services::ServiceProvider;

/// The manifests of the extensions that declare the services.
pub const MANIFESTS: &[&str] = &[
    #[cfg(feature = "docker")]
    include_str!("../../../extensions/services/docker/extension.toml"),
];

/// Where their programs live, for the toolchain service.
pub const TOOLCHAIN_PROBES: &[&str] = &[
    #[cfg(feature = "docker")]
    ide_svc_docker::TOOLCHAIN_PROBES,
];

/// The code that answers for each service, by the service's full id.
/// Making them runs and contacts nothing.
pub fn providers() -> Vec<(&'static str, Arc<dyn ServiceProvider>)> {
    vec![
        #[cfg(feature = "docker")]
        (
            ide_svc_docker::KIND,
            Arc::new(ide_svc_docker::Docker::default()),
        ),
    ]
}
