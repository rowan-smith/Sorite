//! Local extension packages (P4-035, ADR 0113): one file a person gives to
//! another, checked before anything is written.
//!
//! A package is a ZIP file with the extension's `extension.toml`, a
//! listing ([`LISTING_FILE`]) and any data files. The listing names every
//! other file with its size and SHA-256, so one digest (the listing's)
//! stands for the whole content. That detects damage and changes; it says
//! nothing about who made the package, because nothing is signed.
//!
//! Packages are untrusted input. Everything is bounded before it is read,
//! names are limited to what every supported platform can store, links are
//! refused, and files are written without execute permission. Nothing in a
//! package runs.

mod format;
mod store;

pub use format::{
    Contents, LISTING_FILE, MAX_FILE_BYTES, MAX_FILES, MAX_PACKAGE_BYTES, PACKAGE_EXTENSION,
    PACKAGE_FORMAT, Package, PackageError, build, folder_unchanged, is_package_path,
    listed_digests, load, load_folder, read, read_folder,
};
pub use store::{Folders, Installed, Kept, install, recover, remove};

/// Whether version `new` comes before `installed` (false when either
/// cannot be read).
pub fn is_older(new: &str, installed: &str) -> bool {
    matches!(
        (semver::Version::parse(new), semver::Version::parse(installed)),
        (Ok(new), Ok(installed)) if new < installed
    )
}
