//! Environment providers: the first-party files provider, a synthetic
//! second registrant, contract admission and private values.

use std::sync::Arc;

use ide_contracts::{ContractVersion, ExtensionId, Origin};
use ide_http::env::{
    EnvFiles, Environment, EnvironmentProvider, EnvironmentQuery, PRIVATE_FILE, Registration,
    Registry, SHARED_FILE, Variable,
};

#[derive(Debug)]
struct Synthetic {
    version: ContractVersion,
}

impl EnvironmentProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic environments"
    }
    fn contract_version(&self) -> ContractVersion {
        self.version
    }
    fn environments(&self, _: &EnvironmentQuery<'_>) -> Result<Vec<Environment>, String> {
        Ok(vec![Environment {
            name: "dev".into(),
            variables: vec![
                Variable {
                    name: "host".into(),
                    value: "synthetic.test".into(),
                    secret: false,
                },
                Variable {
                    name: "extra".into(),
                    value: "from-synthetic".into(),
                    secret: false,
                },
                Variable {
                    name: "vault".into(),
                    value: "hidden".into(),
                    secret: true,
                },
            ],
            providers: vec![],
        }])
    }
}

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(SHARED_FILE),
        r#"{"$shared": {"version": "v1", "host": "shared.test"},
            "dev": {"host": "localhost", "port": 8080, "debug": true, "nested": {"x": 1}},
            "prod": {"host": "example.com"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join(PRIVATE_FILE),
        r#"{"dev": {"token": "dev-secret", "host": "private-host"}}"#,
    )
    .unwrap();
    dir
}

#[test]
fn files_give_shared_and_private_values_and_untrusted_folders_get_no_secrets() {
    let dir = folder();
    let registry = Registry::with_built_ins();
    let (envs, errors) = registry.environments(&EnvironmentQuery {
        root: dir.path(),
        include_private: true,
    });
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        envs.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["dev", "prod"],
        "$shared is merged, not listed"
    );
    let dev = &envs[0];
    assert_eq!(dev.providers, ["sorite.http/env-files"]);
    assert_eq!(dev.get("port").unwrap().value, "8080");
    assert_eq!(dev.get("debug").unwrap().value, "true");
    assert!(dev.get("nested").is_none(), "objects are not values");
    assert_eq!(dev.get("version").unwrap().value, "v1", "from $shared");
    let token = dev.get("token").unwrap();
    assert!(token.secret);
    let host = dev.get("host").unwrap();
    assert_eq!((host.value.as_str(), host.secret), ("private-host", true));
    assert!(
        !format!("{dev:?}").contains("dev-secret"),
        "Debug masks secrets"
    );
    assert_eq!(envs[1].get("host").unwrap().value, "example.com");

    let (envs, _) = registry.environments(&EnvironmentQuery {
        root: dir.path(),
        include_private: false,
    });
    let dev = &envs[0];
    assert!(dev.get("token").is_none());
    assert_eq!(dev.get("host").unwrap().value, "localhost");
    assert!(dev.variables.iter().all(|v| !v.secret));
}

#[test]
fn a_second_registrant_merges_below_the_first_and_bad_ones_are_refused() {
    let dir = folder();
    let mut registry = Registry::with_built_ins();
    let origin = Origin::Extension {
        id: ExtensionId::parse("example.environments").unwrap(),
    };
    assert!(registry.register(Registration {
        provider: Arc::new(Synthetic {
            version: ContractVersion::new(1, 0),
        }),
        origin: origin.clone(),
    }));
    // Same id again, and a newer contract than this build implements.
    assert!(!registry.register(Registration {
        provider: Arc::new(Synthetic {
            version: ContractVersion::new(1, 0),
        }),
        origin: origin.clone(),
    }));
    assert!(
        !registry.register(Registration::built_in(Arc::new(Synthetic {
            version: ContractVersion::new(2, 0),
        })))
    );
    assert_eq!(registry.refused().len(), 2);
    assert!(registry.refused()[1].reason.contains("contract version"));

    let (envs, _) = registry.environments(&EnvironmentQuery {
        root: dir.path(),
        include_private: false,
    });
    let dev = envs.iter().find(|e| e.name == "dev").unwrap();
    assert_eq!(
        dev.get("host").unwrap().value,
        "localhost",
        "the first provider wins"
    );
    assert_eq!(dev.get("extra").unwrap().value, "from-synthetic");
    assert!(
        dev.get("vault").is_none(),
        "secrets need include_private, whoever gives them"
    );
    assert_eq!(dev.providers.len(), 2);

    assert_eq!(registry.unregister_origin(&origin), 1);
    assert_eq!(registry.headers().count(), 1);
}

#[test]
fn broken_and_huge_files_are_reported_without_values() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(SHARED_FILE),
        r#"{"dev": {"password": "leaky-value""#,
    )
    .unwrap();
    let err = EnvFiles
        .environments(&EnvironmentQuery {
            root: dir.path(),
            include_private: true,
        })
        .unwrap_err();
    assert!(err.contains("not valid JSON"));
    assert!(!err.contains("leaky"));
    std::fs::write(dir.path().join(SHARED_FILE), vec![b' '; 2 * 1024 * 1024]).unwrap();
    let (envs, errors) = Registry::with_built_ins().environments(&EnvironmentQuery {
        root: dir.path(),
        include_private: true,
    });
    assert!(envs.is_empty());
    assert!(errors[0].contains("larger than"));
    // No files: no environments, no error.
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        EnvFiles
            .environments(&EnvironmentQuery {
                root: empty.path(),
                include_private: true,
            })
            .unwrap(),
        vec![]
    );
}
