//! Which schema a document uses, with provenance.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use globset::{GlobBuilder, GlobMatcher};
use ide_languages::structured::Format;
use ide_languages::structured::schema::Dialect;
use regex::Regex;

use crate::bundled::{self, BUNDLED, Bundled};

/// Characters of a document looked at for an in-document reference.
pub const HEAD_CHARS: usize = 4096;
/// User associations kept.
pub const MAX_USER_ASSOCIATIONS: usize = 256;

/// Where a schema lives.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SchemaRef {
    Bundled(&'static str),
    /// An `https://` URL (or `http://` on a loopback host).
    Url(String),
    /// A local file (the core checks it is inside a workspace folder).
    File(PathBuf),
    /// A file of an installed extension: `path` below its `folder`.
    Packaged {
        folder: PathBuf,
        path: String,
        label: String,
    },
}

/// Why a document uses its schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    /// `$schema`, a `yaml-language-server` modeline or `#:schema`.
    Document,
    /// The user's `[schemas] associations` entry with this pattern.
    User(String),
    /// The project's `.sorite/schemas.toml` entry with this pattern.
    Project(String),
    /// The bundled file pattern.
    Bundled(String),
    /// An enabled extension's entry with this pattern.
    Extension { extension: String, glob: String },
    /// The document's content (`openapi`, or Kubernetes `apiVersion` and
    /// `kind`).
    Content(String),
}

impl Provenance {
    pub fn describe(&self) -> String {
        match self {
            Self::Document => "referenced by the file".into(),
            Self::User(glob) => format!("your association `{glob}`"),
            Self::Project(glob) => format!("the project's association `{glob}`"),
            Self::Bundled(glob) => format!("built in for `{glob}`"),
            Self::Extension { extension, glob } => {
                format!("from the extension {extension} for `{glob}`")
            }
            Self::Content(what) => format!("detected from {what}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Association {
    pub schema: SchemaRef,
    pub provenance: Provenance,
    /// The reference as written (URL, path or bundled id).
    pub reference: String,
}

struct Pattern {
    matcher: GlobMatcher,
    by_name: bool,
    glob: String,
}

impl Pattern {
    fn new(glob: &str) -> Option<Self> {
        let by_name = !glob.contains('/');
        let pattern = if by_name || glob.starts_with("**/") {
            glob.to_owned()
        } else {
            format!("**/{}", glob.trim_start_matches('/'))
        };
        let matcher = GlobBuilder::new(&pattern)
            .literal_separator(true)
            .build()
            .ok()?
            .compile_matcher();
        Some(Self {
            matcher,
            by_name,
            glob: glob.to_owned(),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        if self.by_name {
            path.file_name().is_some_and(|n| self.matcher.is_match(n))
        } else {
            self.matcher.is_match(path)
        }
    }
}

/// Files named by patterns written as in `[schemas] associations`.
pub struct FilePatterns(Vec<Pattern>);

impl std::fmt::Debug for FilePatterns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|p| &p.glob))
            .finish()
    }
}

impl FilePatterns {
    /// A pattern that cannot be read names nothing.
    pub fn new(globs: &[String]) -> Self {
        Self(globs.iter().filter_map(|g| Pattern::new(g)).collect())
    }

    pub fn matches(&self, path: &Path) -> bool {
        self.0.iter().any(|p| p.matches(path))
    }
}

/// Where a project keeps its schema associations, relative to a workspace
/// folder: a TOML file with an `[associations]` table of glob = schema.
pub const PROJECT_FILE: &str = ".sorite/schemas.toml";
/// Largest project association file read.
pub const MAX_PROJECT_FILE_BYTES: u64 = 64 * 1024;

/// A project's associations (from [`PROJECT_FILE`]). Paths in them are
/// relative to the project folder. They come from the repository, so they
/// rank below the user's own and grant nothing: remote schemas still need
/// the user's permission to download, and local ones must be inside a
/// workspace folder.
pub struct ProjectAssociations {
    root: PathBuf,
    patterns: Vec<(Pattern, String)>,
}

impl std::fmt::Debug for ProjectAssociations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectAssociations")
            .field("root", &self.root)
            .field("patterns", &self.patterns.len())
            .finish()
    }
}

impl ProjectAssociations {
    pub fn new(root: &Path, associations: &BTreeMap<String, String>) -> Self {
        Self {
            root: root.to_path_buf(),
            patterns: associations
                .iter()
                .take(MAX_USER_ASSOCIATIONS)
                .filter_map(|(glob, target)| Some((Pattern::new(glob)?, target.clone())))
                .collect(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.patterns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

/// A schema an enabled extension offers for the files it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContributedSchema {
    pub extension: String,
    pub id: String,
    pub files: Vec<String>,
    pub schema: SchemaRef,
}

/// Compiled associations: the user's, the bundled ones, then those of
/// extensions.
pub struct Associations {
    /// Sorted by extension and id: of two equally specific patterns the
    /// first one wins, whatever order the extensions loaded in.
    contributed: Vec<(Pattern, ContributedSchema)>,
    user: Vec<(Pattern, String)>,
    bundled: Vec<(Pattern, &'static Bundled)>,
    /// A schema is checked as one, by the schema of its draft.
    schemas_too: bool,
}

impl std::fmt::Debug for Associations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Associations")
            .field("user", &self.user.len())
            .finish_non_exhaustive()
    }
}

impl Associations {
    pub fn new(user: &BTreeMap<String, String>) -> Self {
        let user = user
            .iter()
            .take(MAX_USER_ASSOCIATIONS)
            .filter_map(|(glob, target)| Some((Pattern::new(glob)?, target.clone())))
            .collect();
        let bundled = BUNDLED
            .iter()
            .flat_map(|b| {
                b.file_match
                    .iter()
                    .filter_map(move |g| Some((Pattern::new(g)?, b)))
            })
            .collect();
        Self {
            contributed: Vec::new(),
            user,
            bundled,
            schemas_too: false,
        }
    }

    /// Whether a document that is a schema is checked by the schema of its
    /// draft (`sorite.json-schema`).
    pub fn check_schemas(&mut self, on: bool) {
        self.schemas_too = on;
    }

    /// Replace what extensions offer. They rank after the user's, the
    /// project's and the bundled associations, so an extension cannot
    /// change how a file that already has a schema is checked.
    pub fn set_contributed(&mut self, schemas: &[ContributedSchema]) {
        self.contributed = schemas
            .iter()
            .flat_map(|s| {
                s.files
                    .iter()
                    .filter_map(move |g| Some((Pattern::new(g)?, s.clone())))
            })
            .collect();
        self.contributed
            .sort_by(|(_, a), (_, b)| (&a.extension, &a.id).cmp(&(&b.extension, &b.id)));
    }

    /// The schema of the document at `path` (relative to its workspace
    /// folder when it has one) whose text starts with `head`. References
    /// that are paths resolve against `dir`, the document's folder.
    pub fn associate(
        &self,
        path: &Path,
        format: Format,
        head: &str,
        dir: &Path,
    ) -> Option<Association> {
        self.associate_in(path, format, head, dir, None)
    }

    /// [`Associations::associate`] with the project's associations, which
    /// rank after the user's and before the bundled ones.
    pub fn associate_in(
        &self,
        path: &Path,
        format: Format,
        head: &str,
        dir: &Path,
        project: Option<&ProjectAssociations>,
    ) -> Option<Association> {
        if let Some(reference) = document_reference(format, head) {
            return Some(Association {
                schema: resolve(&reference, dir),
                provenance: Provenance::Document,
                reference,
            });
        }
        if self.schemas_too
            && let Some(draft) = draft_of(format, head).and_then(|uri| bundled::find(&uri))
        {
            return Some(Association {
                schema: SchemaRef::Bundled(draft.id),
                provenance: Provenance::Content("its `$schema`".to_owned()),
                reference: draft.id.to_owned(),
            });
        }
        let longest =
            |a: &&(Pattern, String), b: &&(Pattern, String)| a.0.glob.len().cmp(&b.0.glob.len());
        if let Some((pattern, target)) = self
            .user
            .iter()
            .filter(|(p, _)| p.matches(path))
            .max_by(longest)
        {
            return Some(Association {
                schema: resolve(target, dir),
                provenance: Provenance::User(pattern.glob.clone()),
                reference: target.clone(),
            });
        }
        if let Some(project) = project
            && let Some((pattern, target)) = project
                .patterns
                .iter()
                .filter(|(p, _)| p.matches(path))
                .max_by(longest)
        {
            return Some(Association {
                schema: resolve(target, &project.root),
                provenance: Provenance::Project(pattern.glob.clone()),
                reference: target.clone(),
            });
        }
        if let Some((pattern, b)) = self.bundled.iter().find(|(p, _)| p.matches(path)) {
            if b.id == "openapi"
                && let Some(found) = openapi(format, head)
            {
                return Some(found);
            }
            return Some(Association {
                schema: SchemaRef::Bundled(b.id),
                provenance: Provenance::Bundled(pattern.glob.clone()),
                reference: b.id.to_owned(),
            });
        }
        // `max_by_key` keeps the last of equals; the first is wanted.
        if let Some((pattern, s)) = self
            .contributed
            .iter()
            .rev()
            .filter(|(p, _)| p.matches(path))
            .max_by_key(|(p, _)| p.glob.len())
        {
            return Some(Association {
                schema: s.schema.clone(),
                provenance: Provenance::Extension {
                    extension: s.extension.clone(),
                    glob: pattern.glob.clone(),
                },
                reference: format!("{}/{}", s.extension, s.id),
            });
        }
        let found = openapi(format, head);
        match format {
            Format::Yaml => found.or_else(|| kubernetes(head)),
            _ => found,
        }
    }
}

/// Resolve a reference as written: a bundled id or URL, a remote URL, or
/// a path relative to `dir`.
pub fn resolve(reference: &str, dir: &Path) -> SchemaRef {
    if let Some(b) = bundled::find(reference) {
        return SchemaRef::Bundled(b.id);
    }
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return SchemaRef::Url(reference.to_owned());
    }
    let path = reference.strip_prefix("file://").unwrap_or(reference);
    SchemaRef::File(dir.join(path))
}

fn head(text: &str) -> &str {
    match text.char_indices().nth(HEAD_CHARS) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// A schema named inside the document: `"$schema"` (JSON), a
/// `# yaml-language-server: $schema=` modeline (YAML), or `#:schema`
/// (TOML). References to the JSON Schema meta-schemas are ignored: such
/// a document is itself a schema.
pub fn document_reference(format: Format, text: &str) -> Option<String> {
    static JSON: OnceLock<Regex> = OnceLock::new();
    static YAML: OnceLock<Regex> = OnceLock::new();
    static TOML: OnceLock<Regex> = OnceLock::new();
    let text = head(text);
    let found = match format {
        Format::Json | Format::Jsonc => JSON
            .get_or_init(|| Regex::new(r#""\$schema"\s*:\s*"([^"\s]{1,2048})""#).expect("valid"))
            .captures(text),
        Format::Yaml => YAML
            .get_or_init(|| {
                Regex::new(r"(?m)^\s*#\s*yaml-language-server\s*:\s*\$schema=(\S{1,2048})")
                    .expect("valid")
            })
            .captures(text),
        Format::Toml => TOML
            .get_or_init(|| Regex::new(r"(?m)^#:schema\s+(\S{1,2048})").expect("valid"))
            .captures(text),
        Format::Lines(_) => return None,
        // Front matter: YAML between `---` lines or TOML between `+++`.
        Format::Markdown => {
            return if text.starts_with("+++") {
                document_reference(Format::Toml, text)
            } else if text.starts_with("---") {
                document_reference(Format::Yaml, text)
            } else {
                None
            };
        }
    }?;
    let reference = found.get(1)?.as_str().to_owned();
    (!reference.contains("json-schema.org/")).then_some(reference)
}

/// What the `$schema` of a schema says: the address of its draft.
pub fn draft_of(format: Format, text: &str) -> Option<String> {
    static YAML: OnceLock<Regex> = OnceLock::new();
    let text = head(text);
    let found = match format {
        Format::Json | Format::Jsonc => top_level_text(text, &["$schema"])?,
        Format::Yaml => YAML
            .get_or_init(|| {
                Regex::new(r#"(?m)^["']?\$schema["']?[ \t]*:[ \t]+["']?([^\s"']{1,2048})"#)
                    .expect("valid")
            })
            .captures(text)?
            .get(1)?
            .as_str()
            .to_owned(),
        _ => return None,
    };
    Dialect::named(&found).map(|d| d.uri().to_owned())
}

/// The version of an OpenAPI document, by its own `openapi` field
/// (`3.1.0`), or of a Swagger document (`2.0`). Only the beginning of the
/// text is looked at.
pub fn openapi_version(format: Format, text: &str) -> Option<String> {
    static YAML: OnceLock<Regex> = OnceLock::new();
    let text = head(text);
    let version = match format {
        Format::Yaml => YAML
            .get_or_init(|| {
                Regex::new(
                    r#"(?m)^["']?(?:openapi|swagger)["']?[ \t]*:[ \t]+["']?(\d+\.\d+[^\s"'#]*)"#,
                )
                .expect("valid")
            })
            .captures(text)?
            .get(1)?
            .as_str()
            .to_owned(),
        Format::Json | Format::Jsonc => top_level_text(text, &["openapi", "swagger"])?,
        _ => return None,
    };
    (version.len() <= 32 && version.starts_with(|c: char| c.is_ascii_digit())).then_some(version)
}

/// The text of the first member of a JSON object that has one of these
/// names, as far as `text` goes. Nested objects are passed over.
fn top_level_text(text: &str, names: &[&str]) -> Option<String> {
    let mut depth = 0;
    let mut name: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ',' if depth == 1 => name = None,
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => s.extend(chars.next()),
                        c => s.push(c),
                    }
                }
                if depth == 1 {
                    match &name {
                        None => name = Some(s),
                        Some(n) if names.contains(&n.as_str()) => return Some(s),
                        Some(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// OpenAPI documents that have a bundled schema, by their version.
fn openapi(format: Format, text: &str) -> Option<Association> {
    let version = openapi_version(format, text)?;
    let id = match version.split('.').collect::<Vec<_>>()[..] {
        ["3", "0", ..] => "openapi-3.0",
        ["3", "1", ..] => "openapi-3.1",
        ["3", "2", ..] => "openapi-3.2",
        _ => return None,
    };
    Some(Association {
        schema: SchemaRef::Bundled(id),
        provenance: Provenance::Content(format!("`openapi: {version}`")),
        reference: id.to_owned(),
    })
}

/// Kubernetes objects the bundled schemas cover, by `apiVersion` and `kind`.
fn kubernetes(text: &str) -> Option<Association> {
    static KIND: OnceLock<Regex> = OnceLock::new();
    static VERSION: OnceLock<Regex> = OnceLock::new();
    let text = head(text);
    let kind = KIND.get_or_init(|| Regex::new(r"(?m)^kind:\s*([A-Za-z]+)\s*$").expect("valid"));
    let version =
        VERSION.get_or_init(|| Regex::new(r"(?m)^apiVersion:\s*(\S+)\s*$").expect("valid"));
    let kind = kind.captures(text)?.get(1)?.as_str();
    let version = version.captures(text)?.get(1)?.as_str();
    let id = match (version, kind) {
        ("v1", "Service") => "kubernetes-service",
        ("v1", "ConfigMap") => "kubernetes-configmap",
        _ => return None,
    };
    Some(Association {
        schema: SchemaRef::Bundled(id),
        provenance: Provenance::Content(format!("`apiVersion: {version}` and `kind: {kind}`")),
        reference: id.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(
        a: &Associations,
        path: &str,
        format: Format,
        head: &str,
    ) -> Option<(SchemaRef, Provenance)> {
        a.associate(Path::new(path), format, head, Path::new("/ws/dir"))
            .map(|x| (x.schema, x.provenance))
    }

    #[test]
    fn document_reference_user_bundled_and_content_in_order() {
        let mut user = BTreeMap::new();
        user.insert("deploy/*.yaml".to_owned(), "schemas/deploy.json".to_owned());
        user.insert(
            "special.json".to_owned(),
            "https://example.test/s.json".to_owned(),
        );
        user.insert("Cargo.toml".to_owned(), "cargo".to_owned());
        let a = Associations::new(&user);
        assert_eq!(
            pick(&a, ".github/workflows/ci.yml", Format::Yaml, "on: push\n"),
            Some((
                SchemaRef::Bundled("github-workflow"),
                Provenance::Bundled(".github/workflows/*.yml".into())
            ))
        );
        assert_eq!(
            pick(
                &a,
                "Cargo.toml",
                Format::Toml,
                "#:schema ./local.json\n[package]\n"
            ),
            Some((
                SchemaRef::File("/ws/dir/./local.json".into()),
                Provenance::Document
            ))
        );
        assert_eq!(
            pick(&a, "Cargo.toml", Format::Toml, "[package]\n").map(|x| x.1),
            Some(Provenance::User("Cargo.toml".into())),
            "the user's association wins over the built-in one"
        );
        let mut shared = BTreeMap::new();
        shared.insert(
            "Cargo.toml".to_owned(),
            "https://example.test/c.json".to_owned(),
        );
        shared.insert("conf/*.yaml".to_owned(), "schemas/conf.json".to_owned());
        let project = ProjectAssociations::new(Path::new("/ws"), &shared);
        let pick_in = |path: &str, format, head| {
            a.associate_in(
                Path::new(path),
                format,
                head,
                Path::new("/ws/dir"),
                Some(&project),
            )
            .map(|x| (x.schema, x.provenance))
        };
        assert_eq!(
            pick_in("Cargo.toml", Format::Toml, "[package]\n").map(|x| x.1),
            Some(Provenance::User("Cargo.toml".into())),
            "the user's association wins over the project's"
        );
        assert_eq!(
            pick_in("conf/app.yaml", Format::Yaml, "a: 1\n"),
            Some((
                SchemaRef::File("/ws/schemas/conf.json".into()),
                Provenance::Project("conf/*.yaml".into())
            )),
            "project paths are relative to the project folder"
        );
        assert_eq!(
            pick_in(".github/workflows/ci.yml", Format::Yaml, "on: push\n").map(|x| x.1),
            Some(Provenance::Bundled(".github/workflows/*.yml".into()))
        );
        assert_eq!(
            pick(&a, "x/deploy/a.yaml", Format::Yaml, "a: 1\n").map(|x| x.0),
            Some(SchemaRef::File("/ws/dir/schemas/deploy.json".into()))
        );
        assert_eq!(
            pick(&a, "special.json", Format::Json, "{}").map(|x| x.0),
            Some(SchemaRef::Url("https://example.test/s.json".into()))
        );
        assert_eq!(
            pick(
                &a,
                "data.json",
                Format::Json,
                "{\"$schema\": \"https://json.schemastore.org/package.json\"}"
            )
            .map(|x| x.0),
            Some(SchemaRef::Bundled("package")),
            "a known URL uses the bundled copy"
        );
        assert_eq!(
            pick(
                &a,
                "s.json",
                Format::Json,
                "{\"$schema\": \"http://json-schema.org/draft-07/schema#\"}"
            ),
            None
        );
        assert_eq!(
            pick(
                &a,
                "x.yaml",
                Format::Yaml,
                "# yaml-language-server: $schema=https://h.test/x.json\na: 1\n"
            )
            .map(|x| x.0),
            Some(SchemaRef::Url("https://h.test/x.json".into()))
        );
        assert_eq!(
            pick(
                &a,
                "svc.yaml",
                Format::Yaml,
                "apiVersion: v1\nkind: Service\nmetadata:\n  name: x\n"
            )
            .map(|x| x.0),
            Some(SchemaRef::Bundled("kubernetes-service"))
        );
        assert_eq!(pick(&a, "notes.yaml", Format::Yaml, "a: 1\n"), None);
        // Extensions come after everything a file already has.
        let mut a = a;
        let offered = |extension: &str, files: &[&str], schema: &'static str| ContributedSchema {
            extension: extension.into(),
            id: "s".into(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            schema: SchemaRef::Bundled(schema),
        };
        a.set_contributed(&[
            offered("b.desk", &["notes.yaml", "package.json"], "cargo"),
            offered("a.desk", &["notes.yaml", "team/notes.yaml"], "package"),
        ]);
        let (schema, why) = pick(&a, "notes.yaml", Format::Yaml, "a: 1\n").unwrap();
        assert_eq!(schema, SchemaRef::Bundled("package"), "first by id");
        assert_eq!(why.describe(), "from the extension a.desk for `notes.yaml`");
        assert_eq!(
            pick(&a, "package.json", Format::Json, "{}").map(|x| x.0),
            Some(SchemaRef::Bundled("package")),
            "the built-in association stays"
        );
        assert_eq!(
            pick(&a, "tsconfig.build.json", Format::Jsonc, "{}").map(|x| x.0),
            Some(SchemaRef::Bundled("tsconfig"))
        );
    }
}
