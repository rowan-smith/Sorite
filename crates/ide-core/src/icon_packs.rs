//! Icon packs as data (ADR 0065, P4-035): the mapping file, the lookup
//! tables made from it, and the packs extensions contribute.
//!
//! A mapping file and its assets come from someone's extension, so both
//! are untrusted. The mapping is bounded and checked as a whole on a
//! worker: a contributed pack with any error is not used at all. An asset
//! is only named here, with the SHA-256 its bytes must have; the bytes
//! are read, compared and checked when the icon is first drawn, and the
//! buffer that was checked is the one that is drawn ([`AssetFile::read`]).
//!
//! The built-in packs use the same mapping schema, with built-in glyphs
//! only, and never touch any of the file handling.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_contracts::IconTone;
use ide_contracts::appearance::{
    AssetRef, Badge, Family, Glyph, Key, PackAsset, ParsedKey, Slot, Tint, parse_key,
};
use ide_extensions::package::{self, Contents, is_package_path};
use ide_extensions::{Contributed, IconPackContribution, Manifest};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::appearance::{AssetSpec, MAX_NAME, MAX_OVERRIDES, Overrides};
use crate::fsio;

/// Largest mapping file.
pub const MAX_MAPPING_BYTES: usize = 1024 * 1024;
/// Entries over every table of one mapping file.
pub const MAX_ENTRIES: usize = 8192;
/// Assets of one pack.
pub const MAX_ASSETS: usize = 2048;
/// Problems reported for one pack; the rest are counted.
const MAX_PROBLEMS: usize = 20;
/// Characters of one of them: names in it come from the pack.
const MAX_PROBLEM: usize = 300;

/// A mapping file (section 6 of the specification).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct MappingFile {
    defaults: BTreeMap<String, String>,
    assets: BTreeMap<String, MappedAsset>,
    names: BTreeMap<String, String>,
    extensions: BTreeMap<String, String>,
    folders: BTreeMap<String, String>,
    map: BTreeMap<String, String>,
    overlays: BTreeMap<String, String>,
}

/// An asset as written: a built-in glyph, or SVG files of the extension.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct MappedAsset {
    glyph: Option<String>,
    badge: Option<String>,
    /// `text`, `original` or a tone. Glyphs default to `text`, files to
    /// `original`.
    tint: Option<String>,
    svg: Option<String>,
    sha256: Option<String>,
    light: Option<String>,
    sha256_light: Option<String>,
    dark: Option<String>,
    sha256_dark: Option<String>,
    high_contrast: Option<String>,
    sha256_high_contrast: Option<String>,
}

/// One drawable entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub asset: AssetRef,
    pub tint: Tint,
    /// It has a file of its own for high contrast.
    pub high_contrast: bool,
}

impl Entry {
    pub(crate) fn builtin(asset: AssetRef, tint: Tint) -> Self {
        Self {
            asset,
            tint,
            high_contrast: false,
        }
    }
}

fn tint_of(name: Option<&str>, default: Tint) -> Result<Tint, String> {
    match name {
        None => Ok(default),
        Some("text") => Ok(Tint::Text),
        Some("original") => Ok(Tint::Original),
        Some(tone) => IconTone::parse(tone)
            .map(Tint::Tone)
            .ok_or_else(|| format!("`{}` is not a tint", short(tone))),
    }
}

fn glyph_entry(glyph: &str, badge: Option<&str>, tint: Option<&str>) -> Result<Entry, String> {
    let found =
        Glyph::parse(glyph).ok_or_else(|| format!("`{}` is not a built-in glyph", short(glyph)))?;
    let badge = badge.map(Badge::new).transpose()?;
    Ok(Entry::builtin(
        AssetRef::Builtin {
            glyph: found,
            badge,
        },
        tint_of(tint, Tint::Text)?,
    ))
}

impl AssetSpec {
    fn entry(&self) -> Result<Entry, String> {
        glyph_entry(&self.glyph, self.badge.as_deref(), self.tint.as_deref())
    }
}

pub(crate) fn short(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

/// Lowercase ASCII, as every name and extension table is keyed.
pub(crate) fn fold(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// Which of an asset's files is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Variant {
    Dark,
    Light,
    HighContrast,
}

/// A file of a pack, and the digest its bytes must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssetFile {
    /// Relative to the extension's folder.
    pub path: Box<str>,
    pub sha256: [u8; 32],
}

impl AssetFile {
    /// The file's bytes, read once and exactly the ones the mapping
    /// names. The caller checks and draws this buffer, so nothing can
    /// change in between.
    pub(crate) fn read(&self, folder: &Path) -> Result<Vec<u8>, String> {
        let bytes = read_in(folder, &self.path, ide_svg::MAX_BYTES)?;
        if sha256(&bytes) == self.sha256 {
            Ok(bytes)
        } else {
            Err(format!(
                "{} is not the file the pack was made with",
                self.path
            ))
        }
    }
}

/// The files of one asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssetFiles {
    pub base: AssetFile,
    pub light: Option<AssetFile>,
    pub dark: Option<AssetFile>,
    pub high_contrast: Option<AssetFile>,
}

impl AssetFiles {
    pub(crate) fn of(&self, variant: Variant) -> &AssetFile {
        match variant {
            Variant::Dark => &self.dark,
            Variant::Light => &self.light,
            Variant::HighContrast => &self.high_contrast,
        }
        .as_ref()
        .unwrap_or(&self.base)
    }

    fn all(&self) -> impl Iterator<Item = &AssetFile> {
        [&self.light, &self.dark, &self.high_contrast]
            .into_iter()
            .flatten()
            .chain([&self.base])
    }
}

/// A pack's tables, keyed for allocation-free lookups.
#[derive(Debug, Default)]
pub(crate) struct Pack {
    /// Folded `name` and `parent/name`.
    pub names: HashMap<Box<str>, Entry>,
    /// Folded `ext`, `compound.ext` and `parent/ext`.
    pub extensions: HashMap<Box<str>, Entry>,
    /// Folded folder names, with `.open` variants.
    pub folders: HashMap<Box<str>, Entry>,
    /// Closed keys.
    pub map: HashMap<Key, Entry>,
    /// Open-family keys by family, kept as identifiers: bound whenever the
    /// identifier is registered.
    pub open: HashMap<Family, HashMap<Box<str>, Entry>>,
    /// Roles and modifiers drawn as overlays.
    pub overlays: HashMap<Key, Entry>,
    /// Files, by [`PackAsset::asset`].
    pub files: Vec<AssetFiles>,
}

/// Problems found loading a pack or the overrides.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub errors: Vec<String>,
    /// Keys of a newer registry: ignored.
    pub ignored: Vec<String>,
}

/// Where the digests a mapping leaves out come from, and which load the
/// assets belong to.
struct Source<'a> {
    pack: u32,
    listed: &'a BTreeMap<String, String>,
}

impl Pack {
    /// A built-in pack: glyphs only.
    pub(crate) fn builtin(text: &str) -> Result<(Pack, Report), String> {
        Self::parse(text, None)
    }

    fn parse(text: &str, source: Option<&Source<'_>>) -> Result<(Pack, Report), String> {
        let file: MappingFile = toml::from_str(text).map_err(|e| e.message().trim().to_owned())?;
        let entries = file.defaults.len()
            + file.names.len()
            + file.extensions.len()
            + file.folders.len()
            + file.map.len()
            + file.overlays.len();
        if entries > MAX_ENTRIES {
            return Err(format!("more than {MAX_ENTRIES} entries"));
        }
        if file.assets.len() > MAX_ASSETS {
            return Err(format!("more than {MAX_ASSETS} assets"));
        }
        let mut report = Report::default();
        let mut pack = Pack::default();
        let mut assets = HashMap::new();
        for (name, spec) in &file.assets {
            match pack.add_asset(spec, source) {
                Ok(entry) => {
                    assets.insert(name.as_str(), entry);
                }
                Err(e) => {
                    report.errors.push(format!("asset `{}`: {e}", short(name)));
                }
            }
        }
        // An asset with an error is not missing as well.
        let asset = |report: &mut Report, name: &str| {
            let found = assets.get(name).copied();
            if found.is_none() && !file.assets.contains_key(name) {
                report
                    .errors
                    .push(format!("`{}` is not an asset of this pack", short(name)));
            }
            found
        };
        for (default, name) in &file.defaults {
            let key = match default.as_str() {
                "file" => "resource.file",
                "folder" => "resource.folder",
                "folder_open" => "resource.folder.open",
                "root" => "resource.root",
                "root_open" => "resource.root.open",
                other => {
                    report
                        .errors
                        .push(format!("`{}` is not a default", short(other)));
                    continue;
                }
            };
            if let Some(entry) = asset(&mut report, name) {
                pack.map.insert(Key::of(key), entry);
            }
        }
        let tables = [
            (&file.names, &mut pack.names, "names"),
            (&file.extensions, &mut pack.extensions, "extensions"),
            (&file.folders, &mut pack.folders, "folders"),
        ];
        for (from, into, table) in tables {
            for (name, target) in from {
                if let Some(entry) = asset(&mut report, target) {
                    insert_folded(&mut report, into, table, name, entry);
                }
            }
        }
        for (key, target) in &file.map {
            if source.is_some()
                && key
                    .strip_prefix("workbench.")
                    .and_then(Glyph::parse)
                    .is_some_and(Glyph::is_protected)
            {
                report.errors.push(format!(
                    "`{key}` is reserved: Sorite warns and marks evidence with it"
                ));
                continue;
            }
            if let Some(entry) = asset(&mut report, target) {
                pack.insert_key(&mut report, key, entry, false);
            }
        }
        for (key, target) in &file.overlays {
            if let Some(entry) = asset(&mut report, target) {
                pack.insert_key(&mut report, key, entry, true);
            }
        }
        Ok((pack, report))
    }

    fn add_asset(
        &mut self,
        spec: &MappedAsset,
        source: Option<&Source<'_>>,
    ) -> Result<Entry, String> {
        let Some(svg) = &spec.svg else {
            if spec.light.is_some() || spec.dark.is_some() || spec.high_contrast.is_some() {
                return Err("variants need `svg`".into());
            }
            if [
                &spec.sha256,
                &spec.sha256_light,
                &spec.sha256_dark,
                &spec.sha256_high_contrast,
            ]
            .iter()
            .any(|d| d.is_some())
            {
                return Err("only files have a digest".into());
            }
            let glyph = spec.glyph.as_deref().ok_or("needs `svg` or `glyph`")?;
            return glyph_entry(glyph, spec.badge.as_deref(), spec.tint.as_deref());
        };
        let source = source.ok_or("built-in packs have no files")?;
        if spec.glyph.is_some() || spec.badge.is_some() {
            return Err("has a file, so it cannot have `glyph` or `badge`".into());
        }
        let file = |path: &str, digest: &Option<String>| -> Result<AssetFile, String> {
            if !path.ends_with(".svg") || !is_package_path(path) {
                return Err(format!(
                    "`{}` is not an `.svg` file in the extension's folder",
                    short(path)
                ));
            }
            let digest = digest
                .as_deref()
                .or_else(|| source.listed.get(path).map(String::as_str))
                .ok_or_else(|| {
                    format!(
                        "`{}` has no digest; install the extension from a package, which lists them",
                        short(path)
                    )
                })?;
            Ok(AssetFile {
                path: path.into(),
                sha256: parse_digest(digest)
                    .ok_or("a digest is the SHA-256 of the file, as 64 hexadecimal digits")?,
            })
        };
        let variant = |path: &Option<String>, digest: &Option<String>, name: &str| match path {
            Some(path) => file(path, digest).map(Some),
            None if digest.is_some() => Err(format!("has a digest for `{name}` but no file")),
            None => Ok(None),
        };
        let files = AssetFiles {
            base: file(svg, &spec.sha256)?,
            light: variant(&spec.light, &spec.sha256_light, "light")?,
            dark: variant(&spec.dark, &spec.sha256_dark, "dark")?,
            high_contrast: variant(
                &spec.high_contrast,
                &spec.sha256_high_contrast,
                "high_contrast",
            )?,
        };
        let entry = Entry {
            // `MAX_ASSETS` fits.
            asset: AssetRef::Pack(PackAsset {
                pack: source.pack,
                asset: u16::try_from(self.files.len()).map_err(|_| "too many assets")?,
            }),
            tint: tint_of(spec.tint.as_deref(), Tint::Original)?,
            high_contrast: files.high_contrast.is_some(),
        };
        self.files.push(files);
        Ok(entry)
    }

    pub(crate) fn from_overrides(overrides: &Overrides) -> (Pack, Report) {
        let mut report = Report::default();
        let mut pack = Pack::default();
        let tables = [
            (&overrides.names, &mut pack.names, "names"),
            (&overrides.extensions, &mut pack.extensions, "extensions"),
            (&overrides.folders, &mut pack.folders, "folders"),
        ];
        for (from, into, table) in tables {
            for (name, spec) in from.iter().take(MAX_OVERRIDES) {
                match spec.entry() {
                    Ok(entry) => insert_folded(&mut report, into, table, name, entry),
                    Err(e) => report
                        .errors
                        .push(format!("{table} `{}`: {e}", short(name))),
                }
            }
        }
        for (overlay, from) in [(false, &overrides.map), (true, &overrides.overlays)] {
            for (key, spec) in from.iter().take(MAX_OVERRIDES) {
                match spec.entry() {
                    Ok(entry) => pack.insert_key(&mut report, key, entry, overlay),
                    Err(e) => report.errors.push(format!("`{}`: {e}", short(key))),
                }
            }
        }
        (pack, report)
    }

    fn insert_key(&mut self, report: &mut Report, key: &str, entry: Entry, overlay: bool) {
        match parse_key(key) {
            Ok(ParsedKey::Closed(k)) => {
                let modifier = matches!(k.family(), Some(Family::Modifier | Family::Visibility));
                if overlay {
                    if k.is_role() || modifier {
                        self.overlays.insert(k, entry);
                    } else {
                        report
                            .errors
                            .push(format!("`{key}`: only roles and modifiers are overlays"));
                    }
                } else if modifier {
                    report
                        .errors
                        .push(format!("`{key}`: modifiers are only drawn as overlays"));
                } else if self.map.insert(k, entry).is_some() {
                    report
                        .errors
                        .push(format!("`{key}` is also set in `defaults`"));
                }
            }
            Ok(ParsedKey::Open { family, id }) if !overlay => {
                self.open
                    .entry(family)
                    .or_default()
                    .insert(id.into(), entry);
            }
            Ok(ParsedKey::Open { .. }) => report
                .errors
                .push(format!("`{key}`: only roles and modifiers are overlays")),
            Ok(ParsedKey::Forward(_)) => report.ignored.push(key.to_owned()),
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    pub(crate) fn open_entry(&self, family: Family, id: &str) -> Option<Entry> {
        self.open.get(&family)?.get(id).copied()
    }

    /// Estimated memory of the tables.
    pub(crate) fn bytes(&self) -> usize {
        let entry = size_of::<Entry>();
        let named = [&self.names, &self.extensions, &self.folders]
            .into_iter()
            .chain(self.open.values())
            .flat_map(HashMap::keys)
            .map(|k| k.len() + size_of::<Box<str>>() + entry + 1)
            .sum::<usize>();
        let keyed = (self.map.len() + self.overlays.len()) * (size_of::<Key>() + entry + 1);
        let files = self
            .files
            .iter()
            .map(|f| size_of::<AssetFiles>() + f.all().map(|f| f.path.len()).sum::<usize>())
            .sum::<usize>();
        named + keyed + files
    }
}

fn insert_folded(
    report: &mut Report,
    into: &mut HashMap<Box<str>, Entry>,
    table: &str,
    name: &str,
    entry: Entry,
) {
    if name.is_empty() || name.len() > MAX_NAME {
        report
            .errors
            .push(format!("{table}: `{}` is empty or too long", short(name)));
        return;
    }
    if into.insert(fold(name).into(), entry).is_some() {
        report.errors.push(format!(
            "{table}: `{}` is mapped twice (names compare without case)",
            short(name)
        ));
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn parse_digest(text: &str) -> Option<[u8; 32]> {
    let text = text.strip_prefix("sha256:").unwrap_or(text).as_bytes();
    if text.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (byte, pair) in out.iter_mut().zip(text.chunks_exact(2)) {
        let digit = |b: u8| char::from(b).to_digit(16);
        *byte = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

/// Read `path` below `folder`, following no link on the way.
pub(crate) fn read_in(folder: &Path, path: &str, limit: usize) -> Result<Vec<u8>, String> {
    if !is_package_path(path) {
        return Err(format!("{} is not in the extension's folder", short(path)));
    }
    let mut at = folder.to_owned();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        if parts.peek().is_some() {
            let meta = std::fs::symlink_metadata(&at).map_err(|e| format!("{path}: {e}"))?;
            if !meta.is_dir() {
                return Err(format!("{path}: a link or not a folder on the way"));
            }
        }
    }
    fsio::read_bounded(&at, limit)
        .map(|(bytes, _)| bytes)
        .map_err(|e| format!("{path}: {e}"))
}

// ---------------------------------------------------------------------
// Contributed packs
// ---------------------------------------------------------------------

/// A pack an enabled extension contributes. Knowing about it reads no
/// file; it is loaded when it is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPackOffer {
    /// `publisher.extension/id`.
    pub id: String,
    pub extension: String,
    pub label: String,
    pub slots: Vec<Slot>,
    /// The pack that answers what this one does not map.
    pub extends: Option<String>,
    pub license: Option<String>,
    pub attribution: Option<String>,
    /// Written for a newer key registry than this build's.
    pub newer: bool,
    /// The extension's folder and version; `None` for one compiled in,
    /// which has no files.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) mapping: String,
    pub(crate) version: String,
}

impl IconPackOffer {
    pub(crate) fn new(
        contributed: &Contributed<IconPackContribution>,
        folder: Option<PathBuf>,
        version: String,
    ) -> Self {
        let item = &contributed.item;
        Self {
            id: contributed.qualified_id(&item.id),
            extension: contributed.extension_id.clone(),
            label: item.label.clone(),
            slots: item.icon_slots(),
            extends: item.extends.as_ref().map(|p| {
                if p.contains('/') {
                    p.clone()
                } else {
                    contributed.qualified_id(p)
                }
            }),
            license: item.license.clone(),
            attribution: item.attribution.clone(),
            newer: item.registry > ide_contracts::appearance::REGISTRY_VERSION.major.into(),
            folder,
            mapping: item.mapping.clone(),
            version,
        }
    }
}

/// A checked pack in use.
#[derive(Debug)]
pub(crate) struct LoadedPack {
    /// [`PackAsset::pack`] of its assets.
    pub serial: u32,
    pub folder: PathBuf,
    pub pack: Pack,
    pub ignored: Vec<String>,
}

impl LoadedPack {
    pub(crate) fn file(&self, asset: PackAsset, variant: Variant) -> Option<&AssetFile> {
        self.pack
            .files
            .get(usize::from(asset.asset))
            .map(|f| f.of(variant))
    }
}

/// Read a pack's mapping file and build its tables, on a worker.
#[derive(Debug)]
pub(crate) struct LoadJob {
    pub id: String,
    pub serial: u32,
    pub folder: Option<PathBuf>,
    pub mapping: String,
}

#[derive(Debug)]
pub(crate) struct LoadOutcome {
    pub id: String,
    pub serial: u32,
    pub result: Result<Arc<LoadedPack>, Vec<String>>,
}

impl LoadJob {
    pub(crate) fn run(self) -> LoadOutcome {
        let result = match self.folder {
            Some(folder) => load(folder, &self.mapping, self.serial).map(Arc::new),
            None => Err(vec!["a built-in extension has no icon files".into()]),
        };
        LoadOutcome {
            id: self.id,
            serial: self.serial,
            result,
        }
    }
}

fn load(folder: PathBuf, mapping: &str, serial: u32) -> Result<LoadedPack, Vec<String>> {
    let bytes = read_in(&folder, mapping, MAX_MAPPING_BYTES).map_err(|e| vec![e])?;
    let listed = package::listed_digests(&folder).unwrap_or_default();
    let (pack, ignored) = parse(mapping, &bytes, serial, &listed)?;
    Ok(LoadedPack {
        serial,
        folder,
        pack,
        ignored,
    })
}

/// The tables of a contributed pack and the keys it has for a newer
/// registry, or everything wrong with it: never a part of a pack.
fn parse(
    mapping: &str,
    bytes: &[u8],
    serial: u32,
    listed: &BTreeMap<String, String>,
) -> Result<(Pack, Vec<String>), Vec<String>> {
    let text = std::str::from_utf8(bytes).map_err(|_| vec![format!("{mapping}: not UTF-8")])?;
    let source = Source {
        pack: serial,
        listed,
    };
    let (pack, report) =
        Pack::parse(text, Some(&source)).map_err(|e| bounded(vec![format!("{mapping}: {e}")]))?;
    if report.errors.is_empty() {
        Ok((pack, report.ignored))
    } else {
        Err(bounded(
            report
                .errors
                .into_iter()
                .map(|e| format!("{mapping}: {e}"))
                .collect(),
        ))
    }
}

/// The problems as they may be shown: they quote names out of the file,
/// so control characters are spelled out.
fn bounded(mut problems: Vec<String>) -> Vec<String> {
    let more = problems.len().saturating_sub(MAX_PROBLEMS);
    problems.truncate(MAX_PROBLEMS);
    for problem in &mut problems {
        let control = |c: char| c.is_control() && c != '\n';
        if problem.contains(control) {
            let mut shown = String::with_capacity(problem.len() + 8);
            for c in problem.chars() {
                if control(c) {
                    shown.extend(c.escape_unicode());
                } else {
                    shown.push(c);
                }
            }
            *problem = shown;
        }
        if problem.chars().count() > MAX_PROBLEM {
            *problem = problem.chars().take(MAX_PROBLEM).chain(['…']).collect();
        }
    }
    if more > 0 {
        problems.push(format!("and {more} more"));
    }
    problems
}

/// Check every icon pack of a package, files included, before it is
/// installed. An early report: an asset is checked again when it is
/// drawn.
pub(crate) fn check(manifest: &Manifest, contents: &Contents) -> Vec<String> {
    let mut problems = Vec::new();
    let digests: BTreeMap<String, String> = contents
        .iter()
        .filter(|(path, _)| path.ends_with(".svg"))
        .map(|(path, bytes)| (path.clone(), format!("{:x}", Sha256::digest(bytes))))
        .collect();
    let mut checked = BTreeSet::new();
    for item in &manifest.contributes.icon_packs {
        let mut of_pack = |text: String| problems.push(format!("icon pack `{}`: {text}", item.id));
        let Some(bytes) = contents.get(&item.mapping) else {
            of_pack(format!("{} is missing", item.mapping));
            continue;
        };
        if bytes.len() > MAX_MAPPING_BYTES {
            of_pack(format!(
                "{} is larger than {} KiB",
                item.mapping,
                MAX_MAPPING_BYTES >> 10
            ));
            continue;
        }
        let pack = match parse(&item.mapping, bytes, 0, &digests) {
            Ok((pack, _)) => pack,
            Err(found) => {
                found.into_iter().for_each(of_pack);
                continue;
            }
        };
        for file in pack.files.iter().flat_map(AssetFiles::all) {
            let Some(bytes) = contents.get(&*file.path) else {
                of_pack(format!("{} is missing", file.path));
                continue;
            };
            if sha256(bytes) != file.sha256 {
                of_pack(format!(
                    "{} does not have the digest given for it",
                    file.path
                ));
                continue;
            }
            if !checked.insert(file.path.clone()) {
                continue;
            }
            let drawable = ide_svg::Icon::parse(bytes)
                .map_err(|e| e.to_string())
                .and_then(|i| {
                    if i.cost(ide_svg::MAX_PIXELS) > ide_svg::MAX_COST {
                        Err("too much to draw".into())
                    } else {
                        Ok(())
                    }
                });
            if let Err(why) = drawable {
                of_pack(format!("{}: {why}", file.path));
            }
        }
    }
    bounded(problems)
}

#[cfg(test)]
pub(crate) use tests::test_pack;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A loaded pack of `count` files `0.svg`, `1.svg`… in `folder`, each
    /// with content of its own (`<serial>:<n>`, not an icon).
    pub(crate) fn test_pack(folder: &Path, serial: u32, count: usize) -> Arc<LoadedPack> {
        std::fs::create_dir_all(folder).unwrap();
        let files = (0..count)
            .map(|n| {
                let text = format!("{serial}:{n}");
                std::fs::write(folder.join(format!("{n}.svg")), &text).unwrap();
                AssetFiles {
                    base: AssetFile {
                        path: format!("{n}.svg").into(),
                        sha256: sha256(text.as_bytes()),
                    },
                    light: None,
                    dark: None,
                    high_contrast: None,
                }
            })
            .collect();
        Arc::new(LoadedPack {
            serial,
            folder: folder.to_owned(),
            pack: Pack {
                files,
                ..Pack::default()
            },
            ignored: Vec::new(),
        })
    }

    const SEED: &str = include_str!("../../../fixtures/docs-workspaces/icon-pack/icons/files.toml");
    const DICTIONARY: &[&str] = &[
        "[defaults]\n",
        "[assets]\n",
        "[map]\n",
        "[overlays]\n",
        "[folders]\n",
        "file = \"file\"\n",
        "x = { glyph = \"alert\", badge = \"ABCD\" }\n",
        "x = { glyph = \"file\", tint = \"original\" }\n",
        "x = { svg = \"../a.svg\" }\n",
        "x = { svg = \"icons/svg/file.svg\", sha256 = \"sha256:00\" }\n",
        "x = { light = \"icons/a.svg\" }\n",
        "\"safety.trust\" = \"file\"\n",
        "\"file.extension.\" = \"file\"\n",
        "\"symbol.\u{202e}\" = \"file\"\n",
        "\"\" = \"\"\n",
        "\"a/b.open\" = \"folder\"\n",
        "[[[[",
        "{{{{",
    ];

    /// A mapping file comes from a stranger: whatever it holds, reading
    /// it ends soon with a pack or with a bounded list of problems.
    fn campaign(mut state: u64, inputs: usize) {
        let mut below = |n: usize| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            usize::try_from(state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33).unwrap() % n.max(1)
        };
        // The digests a package's own listing would have.
        let listed: BTreeMap<String, String> = SEED
            .split('"')
            .filter(|t| t.ends_with(".svg"))
            .map(|t| (t.to_owned(), "0".repeat(64)))
            .collect();
        let mut read = 0;
        for input in 0..inputs {
            let mut bytes = SEED.as_bytes().to_vec();
            for _ in 0..1 + below(3) {
                let at = below(bytes.len() + 1);
                let end = (at + below(48)).min(bytes.len());
                match below(4) {
                    0 if at < bytes.len() => bytes[at] ^= 1 << below(8),
                    1 => drop(bytes.drain(at..end)),
                    2 => {
                        let copy = bytes[at..end].to_vec();
                        let to = below(bytes.len() + 1);
                        bytes.splice(to..to, copy);
                    }
                    _ => {
                        let line = DICTIONARY[below(DICTIONARY.len())].repeat(1 + below(3));
                        let at = bytes[..at]
                            .iter()
                            .rposition(|b| *b == b'\n')
                            .map_or(0, |n| n + 1);
                        bytes.splice(at..at, line.bytes());
                    }
                }
            }
            let started = Instant::now();
            match parse("icons/files.toml", &bytes, 0, &listed) {
                Ok(_) => read += 1,
                Err(problems) => {
                    assert!(!problems.is_empty() && problems.len() <= MAX_PROBLEMS + 1);
                    for p in &problems {
                        assert!(p.chars().count() <= MAX_PROBLEM + 1, "input {input}: {p}");
                        assert!(!p.contains(|c: char| c.is_control() && c != '\n'), "{p:?}");
                    }
                }
            }
            assert!(started.elapsed() < Duration::from_secs(2), "input {input}");
        }
        assert!(read > inputs / 100, "only {read} of {inputs} were packs");
    }

    /// Found by the long campaign (seed 51891251635).
    #[test]
    fn a_control_character_in_a_name_is_spelled_out() {
        let text = SEED.replace("\"role.lockfile\"", "\"role.lockfi\\u001b[2J\"");
        assert_ne!(text, SEED);
        let listed: BTreeMap<String, String> = SEED
            .split('"')
            .filter(|t| t.ends_with(".svg"))
            .map(|t| (t.to_owned(), "0".repeat(64)))
            .collect();
        let problems = parse("icons/files.toml", text.as_bytes(), 0, &listed).unwrap_err();
        let said = problems.join("\n");
        assert!(said.contains("role.lockfi\\u{1b}[2J"), "{said}");
        assert!(!said.contains('\u{1b}'), "{said:?}");
    }

    #[test]
    fn a_damaged_mapping_file_is_read_or_refused() {
        campaign(0x5eed, 3000);
    }

    #[test]
    #[ignore = "a long campaign: MAPPING_FUZZ_ITERATIONS (200 000) and MAPPING_FUZZ_SEED"]
    fn damaged_mapping_files_for_a_long_time() {
        let from = |name: &str| std::env::var(name).ok().and_then(|v| v.parse().ok());
        let seed = from("MAPPING_FUZZ_SEED").unwrap_or(0x5eed);
        let inputs = from("MAPPING_FUZZ_ITERATIONS").unwrap_or(200_000);
        println!("seed {seed}, {inputs} inputs");
        campaign(seed | 1, usize::try_from(inputs).unwrap());
    }
}
