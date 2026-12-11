//! Extension management as in the egui app: the installed extensions with
//! an enable switch, and the active profile's name. Enabling or disabling
//! persists in settings and rebuilds the contributions (languages, themes,
//! commands); extension tasks still run only in trusted folders.
//!
//! An extension that asks for permissions (manifest format 4) waits until
//! the user approves them in the frontend host's native prompt
//! ([`Owner::extension_consent_prompt`], [`Owner::grant_extension`]); the
//! page can ask for the extension to be enabled, never grant it anything.

use ide_core::extensions::contracts::BindingStatus;
use ide_core::extensions::{ExtensionSource, ExtensionState};
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// The most extensions listed.
const MAX_EXTENSIONS: usize = 500;
const MAX_ID_BYTES: usize = 256;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireExtensionState {
    Enabled,
    Disabled,
    /// On, waiting for a required extension.
    Waiting {
        reason: String,
    },
    /// Cannot be enabled (incompatible or invalid).
    Broken {
        reason: String,
    },
    /// Asks for permissions not granted in this workspace; turning it on
    /// shows them in a native prompt.
    NeedsConsent {
        reason: String,
    },
    /// Another installation declares the same id, or it conflicts with an
    /// enabled extension: the user resolves it.
    Conflict {
        reason: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub bundled: bool,
    pub state: WireExtensionState,
    /// Its capability bindings and what became of each (active only).
    pub capabilities: Vec<WireCapability>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireCapability {
    pub contract: String,
    pub version: u32,
    pub provider: String,
    pub languages: Vec<String>,
    /// Why it is not in use, if it is not.
    pub unavailable: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionsReply {
    /// Where user extensions are read from.
    pub folder: String,
    pub profile: String,
    pub items: Vec<WireExtension>,
}

/// The native consent prompt for an extension: its text, and the key of
/// what it showed (passed back when the user approves).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentPrompt {
    pub title: String,
    pub message: String,
    pub key: String,
}

impl Owner {
    pub fn extensions_state(&self) -> ExtensionsReply {
        let states = self.ide.capability_states();
        ExtensionsReply {
            folder: self.ide.config_paths().extensions().display().to_string(),
            profile: self.ide.profile().name.clone(),
            items: self
                .ide
                .extensions()
                .records()
                .iter()
                .take(MAX_EXTENSIONS)
                .map(|r| WireExtension {
                    id: r.id.clone(),
                    name: r
                        .manifest
                        .as_ref()
                        .map_or_else(|| r.id.clone(), |m| m.name.clone()),
                    version: r
                        .manifest
                        .as_ref()
                        .map(|m| m.version.clone())
                        .unwrap_or_default(),
                    bundled: matches!(r.source, ExtensionSource::Bundled),
                    capabilities: states
                        .iter()
                        .filter(|c| c.extension == r.id)
                        .take(64)
                        .map(|c| WireCapability {
                            contract: c.binding.contract.clone(),
                            version: c.binding.version,
                            provider: c.binding.provider.clone(),
                            languages: c.binding.languages.clone(),
                            unavailable: match &c.status {
                                BindingStatus::Available => None,
                                BindingStatus::Unsupported(why)
                                | BindingStatus::Incompatible(why) => Some(why.clone()),
                            },
                        })
                        .collect(),
                    state: match &r.state {
                        ExtensionState::Enabled => WireExtensionState::Enabled,
                        ExtensionState::Disabled => WireExtensionState::Disabled,
                        ExtensionState::MissingDependency(reason) => WireExtensionState::Waiting {
                            reason: reason.clone(),
                        },
                        ExtensionState::Incompatible(reason) | ExtensionState::Invalid(reason) => {
                            WireExtensionState::Broken {
                                reason: reason.clone(),
                            }
                        }
                        ExtensionState::NeedsConsent(missing) => WireExtensionState::NeedsConsent {
                            reason: format!(
                                "Asks for {}; turn it on to review",
                                missing.join(", ")
                            ),
                        },
                        ExtensionState::Conflict(reason) => WireExtensionState::Conflict {
                            reason: reason.clone(),
                        },
                    },
                })
                .collect(),
        }
    }

    /// The native prompt's title and message for what enabling `id` asks
    /// the user to approve in this workspace, if anything. Called by the
    /// frontend host only, which shows it outside any web content.
    pub fn extension_consent_prompt(&self, id: &str) -> Option<ConsentPrompt> {
        let request = self.ide.extension_consent(id)?;
        let mut message = format!(
            "{} ({}) asks for these permissions in this workspace:\n",
            request.name, request.extension
        );
        for asked in request.permissions.iter().take(32) {
            message.push_str(&format!(
                "\n• {}: {}\n  Reason given: {}",
                asked.permission,
                asked.permission.summary(),
                asked.reason
            ));
        }
        // Declared language servers and debug adapters (PF-014): the
        // programs that would run, as resolved now.
        let adapters = self.ide.extension_adapters(id);
        if !adapters.is_empty() {
            message.push_str("\n\nPrograms it starts:");
            for adapter in adapters.iter().take(8) {
                message.push_str(&format!("\n• {}", adapter.text()));
            }
        }
        message.push_str(
            "\n\nThe reasons come from the extension itself. You can withdraw these \
             permissions by turning the extension off.",
        );
        Some(ConsentPrompt {
            title: format!("Allow {}?", request.name),
            message,
            key: self.ide.extension_grant_key(&request),
        })
    }

    /// Grant `id` what it asks for. Only the frontend host calls this,
    /// after the user approved [`Owner::extension_consent_prompt`] in its
    /// native prompt; there is no bridge command for it.
    ///
    /// `shown` is [`ConsentPrompt::key`] of the prompt the user approved:
    /// if the extension or a program it starts changed since, nothing is
    /// granted and the user is asked again.
    pub fn grant_extension(&mut self, id: &str, shown: &str) -> Result<(), BridgeError> {
        let current = self
            .ide
            .extension_consent(id)
            .map(|request| self.ide.extension_grant_key(&request));
        if current.as_deref() != Some(shown) {
            return Err(BridgeError::Refused(
                "what the prompt showed has changed; enable the extension again to review it"
                    .into(),
            ));
        }
        self.ide
            .grant_extension(id, true)
            .map_err(BridgeError::Refused)
    }

    pub fn set_extension_enabled(&mut self, id: &str, enabled: bool) -> Result<(), BridgeError> {
        if id.is_empty() || id.len() > MAX_ID_BYTES {
            return Err(BridgeError::Invalid("extension id".into()));
        }
        if !self.ide.extensions().records().iter().any(|r| r.id == id) {
            return Err(BridgeError::NotFound(id.to_owned()));
        }
        self.ide
            .set_extension_enabled(id, enabled)
            .map_err(BridgeError::Refused)
    }
}
