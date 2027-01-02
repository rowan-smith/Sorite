//! What an API offers, whoever says so (P4E-017, proposed ADR 0122):
//! operations with their parameters, bodies, answers and sign-in, in one
//! form for an OpenAPI document, for the endpoints that a framework
//! module finds in code, and for descriptions that are generated.
//!
//! Comparison, documentation, requests and checks are written against
//! this form, so a new source gets them by filling it. A source that does
//! not know something leaves it out and says so in [`Api::unknown`]:
//! what is unknown is never reported as a difference.
//!
//! Like every provider contract this one is data: it holds no reference
//! to a document, opens nothing and sends nothing.

use std::collections::BTreeMap;
use std::ops::Range;

pub use crate::tree::{Node, Value};

/// The version of this contract.
pub const VERSION: &str = "1.0";

/// Where something is written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    /// Relative to the folder that the source was read in, with `/`.
    pub file: String,
    /// Characters. Of an operation or a named schema, its name.
    pub start: usize,
    pub end: usize,
}

impl Place {
    pub fn new(file: &str, range: &Range<usize>) -> Self {
        Self {
            file: file.to_owned(),
            start: range.start,
            end: range.end,
        }
    }
}

/// What a source cannot know of an API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unknown {
    Parameters,
    Bodies,
    Answers,
    SignIn,
}

/// An API as one source describes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Api {
    pub title: String,
    pub version: String,
    pub description: String,
    /// What form the source has (`OpenAPI 3.1.0`).
    pub form: String,
    pub servers: Vec<Server>,
    pub operations: Vec<Operation>,
    pub sign_in: BTreeMap<String, SignIn>,
    pub tags: Vec<Tag>,
    /// The schemas that [`Schema::named`] names.
    pub schemas: BTreeMap<String, Schema>,
    pub unknown: Vec<Unknown>,
    /// What was left out, in words: a reference that is not followed, a
    /// limit.
    pub notes: Vec<String>,
}

impl Api {
    pub fn knows(&self, what: Unknown) -> bool {
        !self.unknown.contains(&what)
    }

    /// A schema, or the one it names, and so on. `None` when a name leads
    /// nowhere or in a circle.
    pub fn resolve<'a>(&'a self, schema: &'a Schema) -> Option<&'a Schema> {
        let mut at = schema;
        for _ in 0..32 {
            match &at.named {
                None => return Some(at),
                Some(name) => at = self.schemas.get(name)?,
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Server {
    /// With its variables filled in by their defaults.
    pub url: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tag {
    pub name: String,
    pub description: String,
}

/// How an API knows who asks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignIn {
    pub kind: SignInKind,
    pub description: String,
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SignInKind {
    /// A key under this name.
    Key {
        name: String,
        place: ParameterPlace,
    },
    /// A scheme of HTTP (`basic`, `bearer`).
    Http {
        scheme: String,
    },
    OAuth2,
    OpenId,
    /// A certificate of the client.
    Certificate,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum ParameterPlace {
    Path,
    #[default]
    Query,
    /// The whole query as one value (OpenAPI 3.2).
    QueryString,
    Header,
    Cookie,
}

impl ParameterPlace {
    pub fn label(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::QueryString => "query string",
            Self::Header => "header",
            Self::Cookie => "cookie",
        }
    }
}

/// Schemes that are asked for together, each with its scopes.
pub type Asked = Vec<(String, Vec<String>)>;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Operation {
    /// Upper case.
    pub method: String,
    /// With `{name}` for its parameters. Of a webhook, its name.
    pub path: String,
    /// The API calls this one, not the other way round.
    pub webhook: bool,
    pub id: Option<String>,
    pub summary: String,
    pub description: String,
    pub deprecated: bool,
    pub tags: Vec<String>,
    pub parameters: Vec<Parameter>,
    pub body: Option<Body>,
    pub answers: Vec<Answer>,
    /// Any one of these, each of them whole: schemes with their scopes.
    /// An empty one is "without sign-in". `None`: nothing is said.
    pub sign_in: Option<Vec<Asked>>,
    /// Instead of the servers of the API, when it has any.
    pub servers: Vec<Server>,
    /// What the API calls back, by name.
    pub callbacks: Vec<String>,
    pub place: Option<Place>,
}

impl Operation {
    /// `GET /orders/{id}`.
    pub fn name(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parameter {
    pub name: String,
    pub within: ParameterPlace,
    pub required: bool,
    pub deprecated: bool,
    pub description: String,
    pub schema: Option<Schema>,
    pub example: Option<Node>,
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Body {
    pub required: bool,
    pub description: String,
    pub content: Vec<Media>,
    pub place: Option<Place>,
}

/// One form that a body can have.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Media {
    /// `application/json`.
    pub kind: String,
    pub schema: Option<Schema>,
    pub example: Option<Node>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Answer {
    /// `200`, `4XX` or `default`.
    pub status: String,
    pub description: String,
    pub headers: Vec<Parameter>,
    pub content: Vec<Media>,
    pub place: Option<Place>,
}

/// What a value may be. What is empty is not said.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Schema {
    /// It is the schema of this name, in [`Api::schemas`]. Only
    /// `description` and `deprecated` can be beside it.
    pub named: Option<String>,
    /// Nothing fits (`false`).
    pub never: bool,
    /// Any of these; `null` among them when it may be missing.
    pub types: Vec<String>,
    pub format: Option<String>,
    pub description: String,
    pub deprecated: bool,
    pub read_only: bool,
    pub write_only: bool,
    /// Only these values.
    pub values: Vec<Node>,
    pub default: Option<Node>,
    pub example: Option<Node>,
    pub properties: Vec<Property>,
    /// Names that are required and have no property here.
    pub required: Vec<String>,
    pub others: Others,
    pub items: Option<Box<Schema>>,
    pub all_of: Vec<Schema>,
    pub any_of: Vec<Schema>,
    pub one_of: Vec<Schema>,
    /// The property that says which one of `one_of` it is.
    pub told_by: Option<String>,
    /// Limits by the words of JSON Schema (`maxLength`, `pattern`).
    pub limits: BTreeMap<String, String>,
    pub place: Option<Place>,
}

/// Members that no property names.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Others {
    /// Nothing is said, which allows them.
    #[default]
    Unsaid,
    Refused,
    Are(Box<Schema>),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Property {
    pub name: String,
    pub required: bool,
    pub schema: Schema,
}

/// The files that a source is read from. A source asks; the host decides
/// what is in reach, and reads unsaved text first.
pub trait Files {
    /// The data of a file, by its place relative to the folder that
    /// everything is read in. `Err` says why there is none.
    fn read(&self, file: &str) -> Result<std::sync::Arc<Node>, String>;
}

/// Reads one kind of API description.
pub trait ApiProvider: Send + Sync + std::fmt::Debug {
    /// Stable id (`sorite.openapi`).
    fn id(&self) -> &'static str;
    /// Shown name.
    fn name(&self) -> &'static str;
    /// Whether this document is of its kind.
    fn reads(&self, root: &Node) -> bool;
    /// What the document describes.
    ///
    /// # Errors
    ///
    /// Why nothing can be read from it.
    fn describe(&self, file: &str, files: &dyn Files) -> Result<Api, String>;
}
