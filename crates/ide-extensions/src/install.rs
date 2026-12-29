//! Installation identity, provenance and grants (ADR 0055, PF-013).
//!
//! Grants attach to an installation the host identified, never to the
//! `publisher.name` a manifest declares for itself. The host assigns an
//! installation key when it first sees a package and records where it came
//! from and the digest of its content. A local folder is identified by its
//! location and declared id: replacing its content keeps the installation,
//! but any permission the new content asks for that was not granted (a new
//! executable included) needs consent again. A package at another location
//! is another installation, with no grants, whatever name it declares.
//!
//! Both records are the user's configuration, never the workspace's, and
//! are bounded. Signing, a registry and revocation are deferred; the
//! record keeps room for a signer.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Installation records kept; the oldest are dropped first.
pub const MAX_INSTALLATIONS: usize = 512;
/// Grant entries kept (installation × workspace); oldest dropped first.
pub const MAX_GRANTS: usize = 2048;

/// Where an installation came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    /// Compiled into Sorite: trusted, never asks for consent.
    BuiltIn,
    /// A folder in the user's extension directory.
    Folder {
        location: PathBuf,
        /// `sha256:<hex>` of the manifest (a Tier 0 package's content).
        digest: String,
        /// Verified signer, once signing exists (always `None` today).
        signer: Option<String>,
    },
}

/// The digest recorded for a package's content.
pub fn digest(content: &[u8]) -> String {
    let hash = Sha256::digest(content);
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in hash {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The package an installation came from (P4-035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageOrigin {
    /// The package file's name when it was installed.
    pub file: String,
    /// [`crate::package::Package::digest`]: covers every file.
    pub digest: String,
    /// The manifest's digest then; another one now means the installed
    /// files were edited.
    pub manifest: String,
}

/// One installation the host recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRecord {
    /// The host's key (`local-<n>`), never reused.
    pub key: String,
    /// The extension id the package declared when installed.
    pub extension: String,
    pub location: PathBuf,
    pub digest: String,
    /// Permissions the content asked for when last seen.
    #[serde(default)]
    pub permissions: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer: Option<String>,
    /// When the host first saw this installation (seconds since the Unix
    /// epoch; `None` for records written before EM-002).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen: Option<u64>,
    /// When its content (digest) or requested permissions last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_changed: Option<u64>,
    /// The package it was installed from; `None` for a folder a person
    /// put there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageOrigin>,
}

fn now() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// What [`Installations::identify`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub key: String,
    /// Seen for the first time (a new installation).
    pub new: bool,
    /// The content changed since it was last seen.
    pub content_changed: bool,
    /// Permissions the content asks for that it did not ask for before.
    pub added_permissions: BTreeSet<String>,
}

/// The host's installation records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installations {
    #[serde(default)]
    next: u64,
    #[serde(default, rename = "install")]
    records: Vec<InstallRecord>,
    #[serde(skip)]
    changed: bool,
}

impl Installations {
    /// Read the records; a missing file is empty. A damaged file is
    /// reported and treated as empty, which loses grants (the safe way).
    pub fn load(path: &Path) -> (Self, Option<String>) {
        load_toml(path)
    }

    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        save_toml(path, &*self)?;
        self.changed = false;
        Ok(())
    }

    /// Number new installations after every key a record or a grant has.
    /// The two are files of their own: when this one was lost, the first
    /// extension found must not get what another one was granted.
    pub(crate) fn number_after(&mut self, grants: &Grants) {
        let used = (self.records.iter().map(|r| &r.key))
            .chain(grants.entries.keys().map(|(install, _)| install))
            .filter_map(|key| key.strip_prefix("local-")?.parse::<u32>().ok())
            .max();
        self.next = self.next.max(used.unwrap_or_default().into());
    }

    pub fn records(&self) -> &[InstallRecord] {
        &self.records
    }

    pub fn get(&self, key: &str) -> Option<&InstallRecord> {
        self.records.iter().find(|r| r.key == key)
    }

    /// Identify a folder package: the same location and declared id is the
    /// same installation; anything else is a new one.
    pub fn identify(
        &mut self,
        location: &Path,
        extension: &str,
        digest: &str,
        permissions: &BTreeSet<String>,
    ) -> Identified {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|r| r.location == location && r.extension == extension)
        {
            let content_changed = record.digest != digest;
            let added: BTreeSet<String> = permissions
                .difference(&record.permissions)
                .cloned()
                .collect();
            if content_changed || record.permissions != *permissions {
                record.digest = digest.to_owned();
                record.permissions = permissions.clone();
                record.last_changed = now();
                self.changed = true;
            }
            return Identified {
                key: record.key.clone(),
                new: false,
                content_changed,
                added_permissions: added,
            };
        }
        self.next += 1;
        let key = format!("local-{}", self.next);
        self.records.push(InstallRecord {
            key: key.clone(),
            extension: extension.to_owned(),
            location: location.to_owned(),
            digest: digest.to_owned(),
            permissions: permissions.clone(),
            signer: None,
            first_seen: now(),
            last_changed: now(),
            package: None,
        });
        if self.records.len() > MAX_INSTALLATIONS {
            self.records.remove(0);
        }
        self.changed = true;
        Identified {
            key,
            new: true,
            content_changed: false,
            added_permissions: permissions.clone(),
        }
    }

    /// Forget every installation at `location`: whatever is put there next
    /// is a new installation. Returns the keys forgotten.
    pub fn forget(&mut self, location: &Path) -> Vec<String> {
        let mut keys = Vec::new();
        self.records.retain(|r| {
            let gone = r.location == location;
            if gone {
                keys.push(r.key.clone());
            }
            !gone
        });
        self.changed |= !keys.is_empty();
        keys
    }

    /// Record the package the installation `key` came from.
    pub fn set_package(&mut self, key: &str, package: PackageOrigin) {
        if let Some(record) = self.records.iter_mut().find(|r| r.key == key) {
            record.package = Some(package);
            self.changed = true;
        }
    }

    /// The installation recorded for a folder whose manifest cannot be
    /// read now (its grants are kept, unused).
    pub fn at(&self, location: &Path) -> Option<&InstallRecord> {
        self.records.iter().find(|r| r.location == location)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct GrantEntry {
    install: String,
    workspace: String,
    permissions: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    adapters: Vec<AdapterApproval>,
}

/// The program the user approved for one declared adapter (PF-014), kept
/// with the grant it belongs to: withdrawing the grant withdraws it. A
/// start compares all of it; any difference asks the user again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterApproval {
    /// The adapter's local id.
    pub adapter: String,
    /// The program the tool resolved to.
    pub path: PathBuf,
    /// Identity text of the program: `sha256:<hex>` or
    /// `stamp:<size>:<modified ns>`.
    pub identity: String,
    /// [`crate::adapters::AdapterContribution::launch_digest`].
    pub launch: String,
}

/// Permissions the user granted, per installation and workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    entries: BTreeMap<(String, String), BTreeSet<String>>,
    approvals: BTreeMap<(String, String), Vec<AdapterApproval>>,
    /// Insertion order, for the bound.
    order: Vec<(String, String)>,
    changed: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct GrantsFile {
    #[serde(default, rename = "grant")]
    grants: Vec<GrantEntry>,
}

impl Grants {
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let (file, error): (GrantsFile, _) = load_toml(path);
        let mut grants = Grants::default();
        for entry in file.grants {
            let key = (entry.install, entry.workspace);
            grants.order.push(key.clone());
            if !entry.adapters.is_empty() {
                let mut adapters = entry.adapters;
                adapters.truncate(crate::adapters::MAX_ADAPTERS);
                grants.approvals.insert(key.clone(), adapters);
            }
            grants.entries.insert(key, entry.permissions);
        }
        (grants, error)
    }

    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let file = GrantsFile {
            grants: self
                .order
                .iter()
                .filter_map(|key| {
                    self.entries.get(key).map(|permissions| GrantEntry {
                        install: key.0.clone(),
                        workspace: key.1.clone(),
                        permissions: permissions.clone(),
                        adapters: self.approvals.get(key).cloned().unwrap_or_default(),
                    })
                })
                .collect(),
        };
        save_toml(path, &file)?;
        self.changed = false;
        Ok(())
    }

    /// Every workspace where `install` holds a grant, with what it holds
    /// there (bounded by [`MAX_GRANTS`]).
    pub fn granted_everywhere(&self, install: &str) -> Vec<(&str, &BTreeSet<String>)> {
        self.entries
            .iter()
            .filter(|((key, _), _)| key == install)
            .map(|((_, workspace), permissions)| (workspace.as_str(), permissions))
            .collect()
    }

    /// What `install` holds in `workspace`.
    pub fn granted(&self, install: &str, workspace: &str) -> Option<&BTreeSet<String>> {
        self.entries
            .get(&(install.to_owned(), workspace.to_owned()))
    }

    /// Record the user's grant (replacing the earlier one).
    pub fn grant(&mut self, install: &str, workspace: &str, permissions: BTreeSet<String>) {
        let key = (install.to_owned(), workspace.to_owned());
        if !self.entries.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.entries.insert(key, permissions);
        while self.order.len() > MAX_GRANTS {
            let oldest = self.order.remove(0);
            self.entries.remove(&oldest);
            self.approvals.remove(&oldest);
        }
        self.changed = true;
    }

    /// Keep only permissions the installation still asks for, in every
    /// workspace (an update that drops a permission drops its grant).
    pub fn retain(&mut self, install: &str, asked: &BTreeSet<String>) {
        for ((key, _), granted) in self.entries.iter_mut() {
            if key == install && !granted.is_subset(asked) {
                granted.retain(|p| asked.contains(p));
                self.changed = true;
            }
        }
    }

    /// Withdraw every grant of `install` in `workspace`.
    pub fn revoke(&mut self, install: &str, workspace: &str) {
        let key = (install.to_owned(), workspace.to_owned());
        self.approvals.remove(&key);
        if self.entries.remove(&key).is_some() {
            self.order.retain(|k| *k != key);
            self.changed = true;
        }
    }

    /// Withdraw every grant and approval of `install`, in every workspace.
    pub fn forget(&mut self, install: &str) {
        let before = self.order.len();
        self.order.retain(|(key, _)| key != install);
        self.entries.retain(|(key, _), _| key != install);
        self.approvals.retain(|(key, _), _| key != install);
        self.changed |= self.order.len() != before;
    }

    /// The programs approved for `install`'s adapters in `workspace`.
    pub fn approvals(&self, install: &str, workspace: &str) -> &[AdapterApproval] {
        self.approvals
            .get(&(install.to_owned(), workspace.to_owned()))
            .map_or(&[], Vec::as_slice)
    }

    /// Record the programs the user approved with a grant (replacing
    /// earlier ones). Without a grant there is nothing to attach them to.
    pub fn approve(&mut self, install: &str, workspace: &str, mut approvals: Vec<AdapterApproval>) {
        let key = (install.to_owned(), workspace.to_owned());
        if !self.entries.contains_key(&key) {
            return;
        }
        approvals.truncate(crate::adapters::MAX_ADAPTERS);
        if approvals.is_empty() {
            self.approvals.remove(&key);
        } else {
            self.approvals.insert(key, approvals);
        }
        self.changed = true;
    }
}

fn load_toml<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> (T, Option<String>) {
    match std::fs::read_to_string(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (T::default(), None),
        Err(err) => (T::default(), Some(format!("{}: {err}", path.display()))),
        Ok(text) if text.len() > 4 * 1024 * 1024 => (
            T::default(),
            Some(format!("{}: larger than 4 MiB", path.display())),
        ),
        Ok(text) => match toml::from_str(&text) {
            Ok(value) => (value, None),
            Err(err) => (
                T::default(),
                Some(format!("{}: {}", path.display(), err.message().trim())),
            ),
        },
    }
}

fn save_toml<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let text = toml::to_string(value).map_err(std::io::Error::other)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("toml.tmp");
    // On the disk before it has the name, so that a power cut leaves the
    // old file or the new one.
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P4H-014: each file can be lost without the other.
    #[test]
    fn a_new_installation_never_gets_the_grant_of_a_lost_one() {
        let mut grants = Grants::default();
        grants.grant("local-1", "/w", set(&["process.languageServer"]));
        grants.grant("local-7", "/w", set(&["process.debugAdapter"]));
        let mut installs = Installations::default();
        installs.number_after(&grants);
        for i in 0..3 {
            let found = installs.identify(Path::new(&format!("/e{i}")), "e", "d", &set(&[]));
            assert_eq!(found.key, format!("local-{}", 8 + i));
            assert_eq!(grants.granted(&found.key, "/w"), None);
        }
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn folders_are_identified_by_location_and_declared_id() {
        let mut installs = Installations::default();
        let a = installs.identify(Path::new("/x/a"), "acme.a", "d1", &set(&["vcs.read"]));
        assert!(a.new);
        assert_eq!(a.added_permissions, set(&["vcs.read"]));
        let again = installs.identify(Path::new("/x/a"), "acme.a", "d1", &set(&["vcs.read"]));
        assert_eq!(again.key, a.key);
        assert!(!again.new && !again.content_changed && again.added_permissions.is_empty());
        let updated = installs.identify(
            Path::new("/x/a"),
            "acme.a",
            "d2",
            &set(&["vcs.read", "process.launch:gopls"]),
        );
        assert_eq!(updated.key, a.key);
        assert!(updated.content_changed);
        assert_eq!(updated.added_permissions, set(&["process.launch:gopls"]));
        // Same name elsewhere, or another name here: new installations.
        let elsewhere = installs.identify(Path::new("/x/b"), "acme.a", "d1", &set(&[]));
        assert!(elsewhere.new && elsewhere.key != a.key);
        let renamed = installs.identify(Path::new("/x/a"), "acme.other", "d1", &set(&[]));
        assert!(renamed.new && renamed.key != a.key);
    }

    #[test]
    fn grants_round_trip_are_bounded_and_follow_permission_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grants.toml");
        let mut grants = Grants::default();
        grants.grant("local-1", "/w", set(&["vcs.read", "tasks.read"]));
        grants.grant("local-1", "/other", set(&["vcs.read"]));
        grants.save(&path).unwrap();
        let (mut loaded, error) = Grants::load(&path);
        assert!(error.is_none());
        assert_eq!(
            loaded,
            Grants {
                changed: false,
                ..grants.clone()
            }
        );
        loaded.retain("local-1", &set(&["tasks.read"]));
        assert_eq!(loaded.granted("local-1", "/w"), Some(&set(&["tasks.read"])));
        assert_eq!(loaded.granted("local-1", "/other"), Some(&set(&[])));
        loaded.revoke("local-1", "/w");
        assert_eq!(loaded.granted("local-1", "/w"), None);
        for i in 0..MAX_GRANTS + 5 {
            loaded.grant(&format!("local-{i}"), "/w", set(&[]));
        }
        assert_eq!(loaded.entries.len(), MAX_GRANTS);
        std::fs::write(&path, "not [ toml").unwrap();
        let (empty, error) = Grants::load(&path);
        assert!(error.is_some() && empty.entries.is_empty());
    }

    #[test]
    fn installations_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("installs.toml");
        let mut installs = Installations::default();
        installs.identify(
            Path::new("/x/a"),
            "acme.a",
            &digest(b"x"),
            &set(&["vcs.read"]),
        );
        installs.save(&path).unwrap();
        let (mut loaded, error) = Installations::load(&path);
        assert!(error.is_none());
        assert_eq!(loaded.records(), installs.records());
        let next = loaded.identify(Path::new("/x/b"), "acme.b", "d", &set(&[]));
        assert_eq!(next.key, "local-2");
        assert!(digest(b"x").starts_with("sha256:2d71"));
    }
}
