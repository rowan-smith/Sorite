//! Data of the Services contract (`sorite.services.resources`, ADR 0067):
//! resources outside the workspace as lazily read trees, the actions a
//! provider declares on them, and their details.
//!
//! Resource kinds, actions and facets are opaque ids a provider declares
//! as data; nothing here knows any service. Every reply is bounded and
//! cleaned by the functions of this module before anything stores or shows
//! it. All text is plain text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ContractError, ContractVersion, ExtensionId, QualifiedId};

/// The Services contract.
pub const SERVICES_CONTRACT: &str = "sorite.services.resources";
/// Its version in this build.
pub const SERVICES_VERSION: ContractVersion = ContractVersion::new(1, 7);

/// Longest node id, in bytes.
pub const MAX_NODE_ID: usize = 256;
/// Most nodes on one page of children, and most ids one read or change
/// names.
pub const MAX_SERVICE_PAGE: usize = 500;
/// Most changed node ids kept apart; more collapse to the whole
/// connection.
pub const MAX_CHANGED_NODES: usize = 256;
/// Most cells beside a node's label.
pub const MAX_SERVICE_CELLS: usize = 8;
/// Longest label, description, status, heading, key or cell, in characters.
pub const MAX_SERVICE_TEXT: usize = 256;
/// Most metrics a service declares: each is one line of a chart.
pub const MAX_METRICS: usize = 8;
/// Fields one way to reach a service has.
pub const MAX_CONNECTION_FIELDS: usize = 16;
/// Longest page cursor, in bytes.
pub const MAX_SERVICE_CURSOR: usize = 1024;
/// Longest filter text, in characters.
pub const MAX_FILTER_TEXT: usize = 256;
/// Largest detail, in bytes of text over all sections.
pub const MAX_DETAIL_BYTES: usize = 256 * 1024;
/// Most sections of a detail.
pub const MAX_DETAIL_SECTIONS: usize = 64;
/// Most rows of a detail, over all its fields and tables.
pub const MAX_DETAIL_ROWS: usize = 1_000;
/// Most entries of each list a service kind declares.
pub const MAX_KIND_ENTRIES: usize = 64;
/// Fields a run type has.
pub const MAX_RUN_FIELDS: usize = 32;
/// Longest value of a run type's field, in bytes.
pub const MAX_RUN_VALUE: usize = 4096;
/// Most arguments of one command, and the bytes of all of them.
pub const MAX_COMMAND_ARGS: usize = 512;
pub const MAX_COMMAND_BYTES: usize = 24 * 1024;
/// Where the place the person allowed goes in
/// [`ServiceProgram::endpoint_args`].
pub const ENDPOINT_PLACE: &str = "{endpoint}";
/// Where the folder goes that the program reads its own settings from, in
/// [`ServiceProgram::settings_args`].
pub const SETTINGS_PLACE: &str = "{settings}";
/// Most nodes one action may take at once.
pub const MAX_ACTION_NODES: u32 = 100;
/// Programs a service uses besides its first.
pub const MAX_SERVICE_TOOLS: usize = 4;
/// Variables Sorite sets for one of them.
pub const MAX_TOOL_VARIABLES: usize = 16;
/// Fields a person fills in before an action.
pub const MAX_ACTION_FIELDS: usize = 8;
/// Lines about what an action would change; the rest is counted.
pub const MAX_ACTION_CHANGES: usize = 32;
/// Longest text that tells one plan from another; a longer one is refused.
pub const MAX_PLAN: usize = 128;
/// Names a kind of workspace file goes by.
pub const MAX_FILE_NAMES: usize = 16;
/// Places a person can be signed in to for one connection.
pub const MAX_SIGN_INS: usize = 16;

/// One typed cell of a row. Every string is plain text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Cell {
    Text(String),
    Number(f64),
    Badge(String),
    Icon(String),
    /// A workspace-relative path, shown as text.
    Path(String),
    /// Milliseconds since the Unix epoch.
    Timestamp(i64),
}

/// A configured service, numbered by the host for one session. Never
/// chosen by a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServiceConnectionId(pub u64);

/// A resource, named by its provider: opaque to the host, and the same for
/// as long as the resource exists.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NodeId(std::sync::Arc<str>);

impl NodeId {
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        if text.is_empty() || text.len() > MAX_NODE_ID || text.chars().any(char::is_control) {
            return Err(ContractError::invalid(
                "node id",
                format!("1 to {MAX_NODE_ID} bytes without control characters"),
            ));
        }
        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeId({:?})", &*self.0)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for NodeId {
    type Error = ContractError;
    fn try_from(text: String) -> Result<Self, ContractError> {
        Self::parse(&text)
    }
}

impl From<NodeId> for String {
    fn from(id: NodeId) -> String {
        id.0.to_string()
    }
}

/// What a status means. Never a colour: themes colour it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    Neutral,
    Active,
    Success,
    Warning,
    Error,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub label: String,
    #[serde(default)]
    pub tone: Tone,
}

/// One resource, or a group of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceNode {
    pub id: NodeId,
    /// A kind the provider declares; it decides the icon and the actions.
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub cells: Vec<Cell>,
    /// It has resources under it, read when it is opened.
    #[serde(default)]
    pub has_children: bool,
    /// The workspace file it is described by, as
    /// [`crate::services::ServiceFiles`] names it: the person can open it
    /// and choose what is read with it. Since 1.5.
    #[serde(default)]
    pub file: Option<String>,
}

/// What a person narrows a tree to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceFilter {
    #[serde(default)]
    pub text: String,
    /// Declared facet id to one of its values.
    #[serde(default)]
    pub facets: std::collections::BTreeMap<String, String>,
}

impl ServiceFilter {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.facets.is_empty()
    }
}

/// Ask for the resources under `parent` (the top level when `None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildrenRequest {
    pub parent: Option<NodeId>,
    /// Empty unless the kind declares that it filters.
    #[serde(default)]
    pub filter: ServiceFilter,
    /// The `next` of the page before.
    #[serde(default)]
    pub page: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChildrenPage {
    pub nodes: Vec<ResourceNode>,
    #[serde(default)]
    pub next: Option<String>,
    /// How many there are in all, when the service says.
    #[serde(default)]
    pub total: Option<u64>,
}

/// What changed in the service, as a provider's watch reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServiceChange {
    /// These resources themselves changed or went away.
    Nodes { ids: Vec<NodeId> },
    /// Resources were added under, or removed from, `root` (the top level
    /// when `None`), or anything below it changed.
    Subtree { root: Option<NodeId> },
    /// Anything may have changed (also after a reconnection).
    All,
}

/// What an operation may do to a service (ADR 0068).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceClass {
    /// List and read.
    Inspect,
    /// Change the state of something that exists.
    Operate,
    /// Remove something for good.
    Destroy,
    /// Run code.
    Execute,
}

impl ServiceClass {
    pub const ALL: [Self; 4] = [Self::Inspect, Self::Operate, Self::Destroy, Self::Execute];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inspect => "inspect",
            Self::Operate => "operate",
            Self::Destroy => "destroy",
            Self::Execute => "execute",
        }
    }

    /// Asked about every time, whatever the provider declares.
    pub fn always_confirmed(self) -> bool {
        matches!(self, Self::Destroy | Self::Execute)
    }
}

/// Where an action is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionPlacement {
    Toolbar,
    ContextMenu,
    /// Beside the row.
    Inline,
}

/// A resource kind a service has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceResourceKind {
    pub id: String,
    pub title: String,
    /// A name from the host's icon set, never a path.
    #[serde(default)]
    pub icon: Option<String>,
}

/// Something a person can do with resources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The resource kinds it applies to.
    pub kinds: Vec<String>,
    /// The classes its effects need, at least one.
    pub classes: Vec<ServiceClass>,
    /// Classes some of its effects may need besides, depending on the
    /// resource. The provider is asked each time ([`ActionNeeds`]).
    /// Since 1.2.
    #[serde(default)]
    pub may_need: Vec<ServiceClass>,
    /// Empty: the context menu.
    #[serde(default)]
    pub placement: Vec<ActionPlacement>,
    /// Ask first, with this sentence. Destroy and Execute are asked about
    /// whether or not there is one.
    #[serde(default)]
    pub confirm: Option<String>,
    /// How many resources it takes at once.
    #[serde(default = "one")]
    pub max_nodes: u32,
    /// It opens a terminal in the resource: the provider says which of its
    /// declared commands, and the host runs it. Needs Execute. Since 1.3.
    #[serde(default)]
    pub terminal: bool,
    /// What the person fills in first. Since 1.5.
    #[serde(default)]
    pub fields: Vec<ServiceRunField>,
    /// The provider is asked what it would do ([`ActionNeeds`]) even when
    /// it may need nothing more. Since 1.6.
    #[serde(default)]
    pub plans: bool,
}

fn one() -> u32 {
    1
}

impl ServiceAction {
    /// The provider has to say first what it would do.
    pub fn is_prepared(&self) -> bool {
        self.plans || !self.may_need.is_empty()
    }

    pub fn needs_confirmation(&self) -> bool {
        self.confirm.is_some() || self.classes.iter().any(|c| c.always_confirmed())
    }

    pub fn is_placed(&self, at: ActionPlacement) -> bool {
        self.placement.contains(&at)
            || (self.placement.is_empty() && at == ActionPlacement::ContextMenu)
    }
}

/// What one action on certain resources really does, as the provider finds
/// out before it is carried out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionNeeds {
    /// Besides the declared classes; each one of the action's `may_need`.
    pub classes: Vec<ServiceClass>,
    /// Why it can do more than usual (`It can change files of this
    /// computer`), shown before the person agrees.
    pub elevated: Option<String>,
    /// What it would change, one line each, shown before the person
    /// agrees. Since 1.5.
    #[serde(default)]
    pub changes: Vec<String>,
    /// Another text whenever anything that decides what happens is another
    /// one. The person agrees to this plan: with another one just before
    /// the start, nothing is done. Since 1.5.
    #[serde(default)]
    pub plan: Option<String>,
}

/// A file of the workspace that describes resources of the service
/// (`[[contributes.services.files]]`). The host looks for the names in
/// folders that may run programs, and only a provider reads what is in it.
/// Since 1.5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceFileKind {
    pub id: String,
    pub title: String,
    /// Its names; the first that is in a folder counts.
    pub names: Vec<String>,
    /// Names with one `*` for any text (`*.farm`). Every file that has one
    /// counts, besides the first of `names`. Since 1.6.
    #[serde(default)]
    pub every: Vec<String>,
    /// Names of files beside it that are read with it, unless the person
    /// chose others. The first that is there counts.
    #[serde(default)]
    pub with: Vec<String>,
    /// The field, of kind `files`, whose choice replaces `with`.
    #[serde(default)]
    pub with_field: Option<String>,
    /// What the person chooses for one file, kept in their own settings.
    #[serde(default)]
    pub fields: Vec<ServiceRunField>,
}

impl ServiceFileKind {
    /// Whether one of the patterns in `every` is about this name.
    pub fn takes_every(&self, name: &str) -> bool {
        self.every.iter().any(|p| {
            p.split_once('*').is_some_and(|(start, end)| {
                name.len() > start.len() + end.len()
                    && name.starts_with(start)
                    && name.ends_with(end)
            })
        })
    }

    pub fn field(&self, id: &str) -> Option<&ServiceRunField> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Everything wrong with what a person chose.
    pub fn check(&self, settings: &BTreeMap<String, String>) -> Vec<String> {
        check_fields(&self.title, &self.fields, settings)
    }
}

/// A way to reach a service of this kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConnectionKind {
    pub id: String,
    pub title: String,
    /// What the person fills in. Since 1.2.
    #[serde(default)]
    pub fields: Vec<ServiceConnectionField>,
    /// It reaches another computer. Since 1.2.
    #[serde(default)]
    pub remote: bool,
}

/// What a field of a connection holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionFieldKind {
    #[default]
    Text,
    /// One of its `values`.
    Choice,
    /// Kept in the credential store and given to the provider for one call
    /// at a time.
    Secret,
}

/// One thing a person fills in to reach a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConnectionField {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: ConnectionFieldKind,
    #[serde(default)]
    pub values: Vec<ServiceFacetValue>,
    #[serde(default)]
    pub required: bool,
    /// What it is when left empty, in words.
    #[serde(default)]
    pub hint: Option<String>,
}

impl ServiceConnectionKind {
    pub fn field(&self, id: &str) -> Option<&ServiceConnectionField> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Check the settings of a connection against the declared fields and
    /// drop empty ones. A secret is never a setting. Whether required ones
    /// are there is [`Self::missing`]: a connection may be kept unfinished.
    pub fn check(
        &self,
        settings: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        for (id, value) in settings {
            let field = self
                .field(id)
                .ok_or_else(|| format!("{} has no field `{}`", self.title, one_word(id)))?;
            if field.kind == ConnectionFieldKind::Secret {
                return Err(format!("{} is kept in the credential store", field.title));
            }
            if value.trim().is_empty() {
                continue;
            }
            if !one_line(value, MAX_SERVICE_TEXT) {
                return Err(format!(
                    "{} is one line of at most {MAX_SERVICE_TEXT} characters",
                    field.title
                ));
            }
            if field.kind == ConnectionFieldKind::Choice
                && !field.values.iter().any(|v| v.id == *value)
            {
                return Err(format!("{} is not one of its choices", field.title));
            }
            out.insert(id.clone(), value.trim().to_owned());
        }
        Ok(out)
    }

    /// The first required field that has no value.
    pub fn missing(
        &self,
        settings: &BTreeMap<String, String>,
        secrets: &BTreeSet<String>,
    ) -> Option<&ServiceConnectionField> {
        self.fields
            .iter()
            .find(|f| f.required && !settings.contains_key(&f.id) && !secrets.contains(&f.id))
    }
}

/// An id somebody else wrote, short enough for a message.
fn one_word(id: &str) -> String {
    clean(id, 64, &mut false)
}

/// A choice that narrows the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceFacet {
    pub id: String,
    pub title: String,
    pub values: Vec<ServiceFacetValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceFacetValue {
    pub id: String,
    pub title: String,
}

/// Text a resource keeps writing (a log), followed while it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceStream {
    pub id: String,
    pub title: String,
    /// The resource kinds that have it.
    pub kinds: Vec<String>,
}

/// What a metric's numbers count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricUnit {
    Count,
    Percent,
    Bytes,
    BytesPerSecond,
    Milliseconds,
}

/// A number a resource has over time, measured while it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceMetric {
    pub id: String,
    pub title: String,
    pub unit: MetricUnit,
    /// The resource kinds that have it.
    pub kinds: Vec<String>,
}

/// Where a line of a stream came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineLevel {
    #[default]
    Normal,
    /// Written to the error output, or marked as an error.
    Error,
}

/// One measurement of one metric of one resource.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub node: NodeId,
    pub metric: String,
    pub value: f64,
}

/// The program the host runs for a provider. A provider starts nothing
/// itself: it names one of these commands and its arguments, and the host
/// finds the program, tells it where the service is and refuses the rest.
/// Since 1.3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceProgram {
    /// A tool the toolchain service finds. Never a path.
    pub tool: String,
    /// Put before every command. One of them holds [`ENDPOINT_PLACE`],
    /// which becomes the place the person allowed.
    pub endpoint_args: Vec<String>,
    /// Put before the place, when the program would otherwise read the
    /// person's own settings: they can name plugins to run and other
    /// places to go. One of them holds [`SETTINGS_PLACE`], which becomes
    /// an empty folder of Sorite's. Since 1.4.
    #[serde(default)]
    pub settings_args: Vec<String>,
    /// Environment variables that change where the program goes or what it
    /// loads: nobody can set them on a run. A name, or a start with `*`.
    #[serde(default)]
    pub refuse_env: Vec<String>,
    pub commands: Vec<ServiceCommand>,
    /// Other programs some commands run instead. Since 1.5.
    #[serde(default)]
    pub tools: Vec<ServiceTool>,
}

/// Another program of a service. It is told where to go by variables only
/// Sorite sets. Since 1.5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceTool {
    /// A tool the toolchain service knows.
    pub tool: String,
    /// One of them holds [`ENDPOINT_PLACE`]; [`SETTINGS_PLACE`] works too.
    pub env: BTreeMap<String, String>,
}

/// One thing the program is run for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceCommand {
    pub id: String,
    /// The fixed words before the provider's arguments.
    #[serde(default)]
    pub words: Vec<String>,
    /// What it may do.
    pub classes: Vec<ServiceClass>,
    /// Options it does not take from the provider, because they would lead
    /// it elsewhere: `--context` also stands for `--context=…`.
    #[serde(default)]
    pub refuse: Vec<String>,
    /// It only reads what the person's own installation says, to find out
    /// where a connection leads. It gets neither a place nor the settings
    /// folder, so it must not reach a service or load anything the
    /// settings name. Since 1.4.
    #[serde(default)]
    pub local: bool,
    /// Runs this one of [`ServiceProgram::tools`]. Since 1.5.
    #[serde(default)]
    pub tool: Option<String>,
    /// Words after the call's options and before its arguments. A command
    /// that has some takes options. Since 1.5.
    #[serde(default)]
    pub then: Vec<String>,
    /// It signs in to one of the connection's places, whose secret it
    /// reads from its input. From then on the call has a settings folder
    /// of its own, which goes with the call. Since 1.6.
    #[serde(default)]
    pub signs_in: bool,
    /// It uses the person's own settings and what they name, such as a
    /// program that keeps their passwords. The question has to say so.
    /// Since 1.6.
    #[serde(default)]
    pub own_settings: bool,
    /// The program takes `--` as the end of its options, and what follows
    /// is for something else, such as a program it starts: `refuse` does
    /// not count there. Before it every argument has the form
    /// `--name=value`, so that nothing can take the `--` for its value.
    /// Since 1.7.
    #[serde(default)]
    pub ends_options: bool,
}

/// A declared command with a provider's arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramCall {
    pub command: String,
    pub args: Vec<String>,
    /// Between the command's words and its `then`; each begins with `-`.
    /// Since 1.5.
    #[serde(default)]
    pub options: Vec<String>,
}

impl ProgramCall {
    pub fn new(
        command: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            command: command.into(),
            args: args.into_iter().map(Into::into).collect(),
            options: Vec::new(),
        }
    }

    /// With options that come before the command's last words.
    #[must_use]
    pub fn with_options(mut self, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options = options.into_iter().map(Into::into).collect();
        self
    }
}

/// Variables that decide which program runs or what it loads.
const DECIDES_WHAT_RUNS: [&str; 6] = ["PATH", "HOME", "USERPROFILE", "LD_*", "DYLD_*", "PATHEXT"];

/// Whether `rule`, which may end in `*`, is about the variable `name`.
fn names(rule: &str, name: &str) -> bool {
    match rule.strip_suffix('*') {
        Some(start) => name
            .get(..start.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(start)),
        None => name.eq_ignore_ascii_case(rule),
    }
}

impl ServiceProgram {
    /// Whether one of its programs is told a folder for settings.
    pub fn takes_settings(&self) -> bool {
        !self.settings_args.is_empty()
            || self
                .tools
                .iter()
                .any(|t| t.env.values().any(|v| v.contains(SETTINGS_PLACE)))
    }

    pub fn command(&self, id: &str) -> Option<&ServiceCommand> {
        self.commands.iter().find(|c| c.id == id)
    }

    /// The whole argument list for `call`: the settings folder, where the
    /// service is, the command's own words, then the provider's arguments.
    /// Refused when it does more than `allowed`, or names a place itself.
    pub fn arguments(
        &self,
        endpoint: &str,
        settings: Option<&str>,
        call: &ProgramCall,
        allowed: &[ServiceClass],
    ) -> Result<Vec<String>, ContractError> {
        let command = self
            .command(&call.command)
            .ok_or(ContractError::Unsupported)?;
        let denied = |reason: String| ContractError::Denied {
            reason,
            needs: None,
        };
        if let Some(class) = command
            .classes
            .iter()
            .find(|c| **c != ServiceClass::Inspect && !allowed.contains(c))
        {
            return Err(denied(format!(
                "`{}` can {}, which this was not asked for",
                command.id,
                class.label()
            )));
        }
        // An empty place would leave the choice to the program.
        if !command.local && endpoint.trim().is_empty() {
            return Err(denied("nobody allowed a place for it yet".into()));
        }
        if let Some(option) = call.options.iter().find(|o| !o.starts_with('-')) {
            return Err(ContractError::invalid(
                "option",
                format!("`{}` is none", one_word(option)),
            ));
        }
        if !call.options.is_empty() && command.then.is_empty() {
            return Err(ContractError::invalid("option", "this command takes none"));
        }
        let end = call.args.iter().position(|a| a == "--");
        let own = match end.filter(|_| command.ends_options) {
            Some(end) => {
                let whole = |a: &&String| a.starts_with("--") && a[2..].contains('=');
                if let Some(option) = call.args[..end].iter().find(|a| !whole(a)) {
                    return Err(ContractError::invalid(
                        "argument",
                        format!("`{}` is not one whole option", one_word(option)),
                    ));
                }
                end
            }
            None => call.args.len(),
        };
        if call
            .options
            .iter()
            .chain(&call.args)
            .any(|a| a.contains('\0'))
        {
            return Err(ContractError::invalid("argument", "it holds a NUL"));
        }
        for arg in call.options.iter().chain(&call.args[..own]) {
            let refused = command.refuse.iter().find(|r| {
                // `-H` takes its value without a space too.
                let short = r.len() == 2 && r.starts_with('-');
                arg.strip_prefix(r.as_str())
                    .is_some_and(|rest| rest.is_empty() || short || rest.starts_with('='))
            });
            if let Some(option) = refused {
                return Err(denied(format!("`{option}` would lead it elsewhere")));
            }
        }
        let mut before = Vec::new();
        if !command.local && command.tool.is_none() {
            if !self.settings_args.is_empty() && !command.own_settings {
                // Without the folder the person's settings would count.
                let folder = settings.ok_or_else(|| ContractError::Unavailable {
                    reason: "the folder for its settings could not be made".into(),
                })?;
                before.extend(
                    self.settings_args
                        .iter()
                        .map(|a| a.replace(SETTINGS_PLACE, folder)),
                );
            }
            before.extend(
                self.endpoint_args
                    .iter()
                    .map(|a| a.replace(ENDPOINT_PLACE, endpoint)),
            );
        }
        let line: Vec<String> = before
            .into_iter()
            .chain(command.words.iter().cloned())
            .chain(call.options.iter().cloned())
            .chain(command.then.iter().cloned())
            .chain(call.args.iter().cloned())
            .collect();
        if line.len() > MAX_COMMAND_ARGS
            || line.iter().map(String::len).sum::<usize>() > MAX_COMMAND_BYTES
        {
            return Err(ContractError::limit("arguments of one command"));
        }
        Ok(line)
    }

    /// The variables Sorite sets for a command, which say where it goes.
    pub fn variables(
        &self,
        command: &str,
        endpoint: &str,
        settings: Option<&str>,
    ) -> Result<Vec<(String, String)>, ContractError> {
        let Some(tool) = self.command(command).and_then(|c| c.tool.as_ref()) else {
            return Ok(Vec::new());
        };
        let tool = self
            .tools
            .iter()
            .find(|t| t.tool == *tool)
            .ok_or(ContractError::Unsupported)?;
        tool.env
            .iter()
            .map(|(name, value)| {
                let mut value = value.replace(ENDPOINT_PLACE, endpoint);
                if value.contains(SETTINGS_PLACE) {
                    let folder = settings.ok_or_else(|| ContractError::Unavailable {
                        reason: "the folder for its settings could not be made".into(),
                    })?;
                    value = value.replace(SETTINGS_PLACE, folder);
                }
                Ok((name.clone(), value))
            })
            .collect()
    }

    /// Whether a person may set this variable for the program.
    pub fn takes_variable(&self, name: &str) -> bool {
        !DECIDES_WHAT_RUNS
            .into_iter()
            .chain(self.refuse_env.iter().map(String::as_str))
            .any(|rule| names(rule, name))
    }

    fn problems(&self, out: &mut Vec<(String, String)>) {
        let mut say = |at: &str, what: String| out.push((format!("program.{at}"), what));
        if !valid_service_local_id(&self.tool) {
            say(
                "tool",
                "the name of a tool the toolchain service knows, not a path".into(),
            );
        }
        if !self
            .endpoint_args
            .iter()
            .any(|a| a.contains(ENDPOINT_PLACE))
        {
            say(
                "endpoint_args",
                format!(
                    "one of them holds `{ENDPOINT_PLACE}`, so that nothing else decides where it goes"
                ),
            );
        }
        let words = |list: &[String]| {
            list.len() <= MAX_KIND_ENTRIES && list.iter().all(|w| one_line(w, MAX_SERVICE_TEXT))
        };
        let wrong = || format!("at most {MAX_KIND_ENTRIES} single lines");
        if !self.settings_args.is_empty()
            && !self
                .settings_args
                .iter()
                .any(|a| a.contains(SETTINGS_PLACE))
        {
            say(
                "settings_args",
                format!("one of them holds `{SETTINGS_PLACE}`"),
            );
        }
        if !words(&self.settings_args) {
            say("settings_args", wrong());
        }
        if !words(&self.endpoint_args) {
            say("endpoint_args", wrong());
        }
        if !words(&self.refuse_env) {
            say("refuse_env", wrong());
        }
        if self.tools.len() > MAX_SERVICE_TOOLS {
            say("tools", format!("at most {MAX_SERVICE_TOOLS}"));
        }
        let mut other = BTreeSet::from([&self.tool]);
        for (i, t) in self.tools.iter().take(MAX_SERVICE_TOOLS).enumerate() {
            if !valid_service_local_id(&t.tool) || !other.insert(&t.tool) {
                say(
                    &format!("tools.{i}.tool"),
                    "the name of another tool the toolchain service knows, not a path".into(),
                );
            }
            if !t.env.values().any(|v| v.contains(ENDPOINT_PLACE)) {
                say(
                    &format!("tools.{i}.env"),
                    format!(
                        "one of them holds `{ENDPOINT_PLACE}`, so that nothing else decides where it goes"
                    ),
                );
            }
            let sound = t.env.len() <= MAX_TOOL_VARIABLES
                && t.env.iter().all(|(name, value)| {
                    !name.is_empty()
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        && !DECIDES_WHAT_RUNS.iter().any(|rule| names(rule, name))
                        && one_line(value, MAX_SERVICE_TEXT)
                });
            if !sound {
                say(
                    &format!("tools.{i}.env"),
                    format!(
                        "at most {MAX_TOOL_VARIABLES} variables of one line, none of which decides what runs"
                    ),
                );
            }
        }
        if self.commands.is_empty() || self.commands.len() > MAX_KIND_ENTRIES {
            say("commands", format!("1 to {MAX_KIND_ENTRIES} commands"));
        }
        let mut seen = BTreeSet::new();
        for (i, c) in self.commands.iter().take(MAX_KIND_ENTRIES).enumerate() {
            if !valid_service_local_id(&c.id) || !seen.insert(&c.id) {
                say(
                    &format!("commands.{i}.id"),
                    "each has an id of its own: lowercase letters, digits, `-` and `_`".into(),
                );
            }
            if !words(&c.words) {
                say(&format!("commands.{i}.words"), wrong());
            }
            if !words(&c.refuse) {
                say(&format!("commands.{i}.refuse"), wrong());
            }
            if !words(&c.then) {
                say(&format!("commands.{i}.then"), wrong());
            }
            if let Some(tool) = &c.tool
                && (c.local || !self.tools.iter().any(|t| t.tool == *tool))
            {
                say(
                    &format!("commands.{i}.tool"),
                    "one of the service's other tools, for a command that is not local".into(),
                );
            }
            if (c.signs_in && (c.local || c.own_settings || !self.takes_settings()))
                || (c.own_settings && (c.local || c.tool.is_some()))
            {
                say(
                    &format!("commands.{i}"),
                    "signing in needs a settings folder, and only the first program that is not \
                     local uses the person's own settings"
                        .into(),
                );
            }
            if c.local && c.classes != [ServiceClass::Inspect] {
                say(
                    &format!("commands.{i}.classes"),
                    "a local command only inspects".into(),
                );
            }
            if c.classes.is_empty() || c.classes.len() > ServiceClass::ALL.len() {
                say(
                    &format!("commands.{i}.classes"),
                    "name what it does: inspect, operate, destroy or execute".into(),
                );
            }
        }
    }
}

/// What a field of a run type holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunFieldKind {
    /// One line.
    #[default]
    Text,
    /// Several values, one on each line.
    Lines,
    /// One of its `values`.
    Choice,
    /// `true` or `false`.
    Flag,
    /// A file or folder inside the workspace folder, relative to it.
    Path,
    /// A whole number, 0 to 10,000. Since 1.5.
    Number,
    /// Paths, one on each line, inside the folder and relative to it. The
    /// host hands them on in full. Since 1.5.
    Files,
}

/// One thing a person fills in for a run. Secrets have no field: they are
/// environment variables of the run configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceRunField {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: RunFieldKind,
    #[serde(default)]
    pub values: Vec<ServiceFacetValue>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub hint: Option<String>,
}

/// Something a run configuration can start in a service: the provider says
/// how, the task runner runs it. Since 1.3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceRunType {
    pub id: String,
    pub title: String,
    /// Everything starting it, and removing what it created, may do.
    pub classes: Vec<ServiceClass>,
    #[serde(default)]
    pub fields: Vec<ServiceRunField>,
}

impl ServiceRunType {
    pub fn field(&self, id: &str) -> Option<&ServiceRunField> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Everything wrong with what was filled in, for the person.
    pub fn check(&self, settings: &BTreeMap<String, String>) -> Vec<String> {
        check_fields(&self.title, &self.fields, settings)
    }
}

/// Everything wrong with what somebody filled in: `whose` fields, as they
/// are declared.
pub fn check_fields(
    whose: &str,
    fields: &[ServiceRunField],
    settings: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (id, value) in settings {
        let Some(field) = fields.iter().find(|f| f.id == *id) else {
            out.push(format!("{} has no field `{}`", whose, one_word(id)));
            continue;
        };
        let title = &field.title;
        if value.trim().is_empty() {
            continue;
        }
        if value.len() > MAX_RUN_VALUE {
            out.push(format!("{title} is longer than {MAX_RUN_VALUE} bytes"));
            continue;
        }
        let lines = matches!(field.kind, RunFieldKind::Lines | RunFieldKind::Files);
        if value
            .chars()
            .any(|c| reorders(c) || (c.is_control() && !(lines && c == '\n')))
        {
            out.push(format!("{title} holds characters that cannot be shown"));
            continue;
        }
        let wrong = match field.kind {
            RunFieldKind::Text | RunFieldKind::Lines => None,
            RunFieldKind::Choice => (!field.values.iter().any(|v| v.id == *value))
                .then_some("is not one of its choices"),
            RunFieldKind::Flag => {
                (!matches!(value.as_str(), "true" | "false")).then_some("is true or false")
            }
            RunFieldKind::Number => (value.trim().len() > 5
                || value.trim().parse::<u32>().is_ok_and(|n| n > 10_000)
                || !value.trim().bytes().all(|b| b.is_ascii_digit()))
            .then_some("is a whole number up to 10,000"),
            RunFieldKind::Files => (!value
                .lines()
                .all(|l| l.trim().is_empty() || inside_folder(l.trim())))
            .then_some("are paths inside the folder, relative to it"),
            RunFieldKind::Path => {
                (!inside_folder(value)).then_some("is a path inside the folder, relative to it")
            }
        };
        out.extend(wrong.map(|w| format!("{title} {w}")));
    }
    for field in fields.iter().filter(|f| f.required) {
        if settings.get(&field.id).is_none_or(|v| v.trim().is_empty()) {
            out.push(format!("{} is missing", field.title));
        }
    }
    out
}

/// Relative, with no way out of its folder, on every system.
fn inside_folder(path: &str) -> bool {
    !path.starts_with(['/', '\\'])
        && path.as_bytes().get(1) != Some(&b':')
        && !path.split(['/', '\\']).any(|part| part == "..")
}

/// What a provider is asked to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    /// The id of the run type.
    pub run: String,
    /// Checked against its fields; nothing empty.
    pub settings: BTreeMap<String, String>,
    /// The names of the variables the program is given. Values, which may
    /// be secret, are never told.
    pub variables: Vec<String>,
    /// The workspace folder. The person trusts it to run programs.
    pub folder: std::path::PathBuf,
    /// Unique to this run. The provider puts it on everything the run
    /// creates, and finds those by it again.
    pub mark: String,
}

/// How to start it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlan {
    /// Runs in the workspace folder for as long as the run lasts.
    pub call: ProgramCall,
    /// Why it can do more than usual. The person has to agree to these
    /// words first.
    pub elevated: Option<String>,
    /// Another text whenever the person agrees to something else, also
    /// where the words are the same. Since 1.7.
    pub terms: Option<String>,
    /// What it would do now, one line each, for the preview. Since 1.7.
    pub changes: Vec<String>,
    /// Something has to be done before the command, which may change the
    /// service: the provider is asked to begin the run with exactly this
    /// plan (`ServiceProvider::begin_run`), or not at all. Another text
    /// whenever anything that decides what happens is another one. Since
    /// 1.7.
    pub begins: Option<String>,
    /// What the command reads from its input. Since 1.7.
    pub input: Option<crate::services::ExecBody>,
    /// Folders the command writes in its output, and the folders of this
    /// computer they are. Since 1.7.
    pub folders: Vec<(String, std::path::PathBuf)>,
}

impl RunPlan {
    /// Only this command.
    pub fn new(call: ProgramCall) -> Self {
        Self {
            call,
            elevated: None,
            terms: None,
            changes: Vec::new(),
            begins: None,
            input: None,
            folders: Vec::new(),
        }
    }

    /// Bound and clean what a provider says. What does not fit is counted.
    pub fn bound(&mut self) {
        self.elevated = self.elevated.as_deref().map(service_line);
        bound_changes(&mut self.changes);
    }
}

/// A terminal inside a resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalPlan {
    pub call: ProgramCall,
}

/// Everything a service kind declares, as data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceKindDescriptor {
    pub id: QualifiedId,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub connection_kinds: Vec<ServiceConnectionKind>,
    pub resource_kinds: Vec<ServiceResourceKind>,
    #[serde(default)]
    pub actions: Vec<ServiceAction>,
    #[serde(default)]
    pub facets: Vec<ServiceFacet>,
    /// The provider narrows its own answers to the filter's text. Without
    /// it, the host filters what has been read.
    #[serde(default)]
    pub filters_text: bool,
    /// Since 1.1.
    #[serde(default)]
    pub streams: Vec<ServiceStream>,
    /// Since 1.1.
    #[serde(default)]
    pub metrics: Vec<ServiceMetric>,
    /// What somebody who may use the service can do to the computer it
    /// runs on. Shown when access is asked for. Since 1.2.
    #[serde(default)]
    pub access_note: Option<String>,
    /// Since 1.3.
    #[serde(default)]
    pub program: Option<ServiceProgram>,
    /// Since 1.3.
    #[serde(default)]
    pub run_types: Vec<ServiceRunType>,
    /// Files of the workspace that describe its resources. Since 1.5.
    #[serde(default)]
    pub files: Vec<ServiceFileKind>,
    /// Since 1.6.
    #[serde(default)]
    pub sign_ins: Option<ServiceSignIns>,
}

/// Places a service goes to by itself that want to know who asks. The
/// person signs in to each for one connection; the secret is in the
/// credential store, and only a command that signs in gets it. Every text
/// is for people. Since 1.6.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceSignIns {
    /// What they are called (`Registries`).
    pub title: String,
    /// One of them (`Registry`).
    pub place: String,
    #[serde(default)]
    pub hint: Option<String>,
    pub user: String,
    pub secret: String,
}

impl ServiceKindDescriptor {
    pub fn run_type(&self, id: &str) -> Option<&ServiceRunType> {
        self.run_types.iter().find(|r| r.id == id)
    }

    pub fn file_kind(&self, id: &str) -> Option<&ServiceFileKind> {
        self.files.iter().find(|f| f.id == id)
    }

    pub fn connection_kind(&self, id: &str) -> Option<&ServiceConnectionKind> {
        self.connection_kinds.iter().find(|k| k.id == id)
    }

    pub fn stream(&self, id: &str) -> Option<&ServiceStream> {
        self.streams.iter().find(|s| s.id == id)
    }

    pub fn metric(&self, id: &str) -> Option<&ServiceMetric> {
        self.metrics.iter().find(|m| m.id == id)
    }

    pub fn extension(&self) -> ExtensionId {
        ExtensionId::parse(self.id.extension()).expect("part of a qualified id")
    }

    pub fn resource_kind(&self, id: &str) -> Option<&ServiceResourceKind> {
        self.resource_kinds.iter().find(|k| k.id == id)
    }

    pub fn action(&self, id: &str) -> Option<&ServiceAction> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// The first problem, as (key path inside the declaration, message).
    pub fn problem(&self) -> Option<(String, String)> {
        self.problems().into_iter().next()
    }

    /// Everything wrong with the declaration.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut title = |path: String, text: &str| {
            if !one_line(text, MAX_SERVICE_TEXT) {
                out.push((
                    path,
                    format!("this is one line of at most {MAX_SERVICE_TEXT} characters"),
                ));
            }
        };
        title("title".into(), &self.title);
        for (i, k) in self.connection_kinds.iter().enumerate() {
            title(format!("connection_kinds.{i}.title"), &k.title);
            for (j, f) in k.fields.iter().enumerate() {
                let at = format!("connection_kinds.{i}.fields.{j}");
                title(format!("{at}.title"), &f.title);
                if let Some(hint) = &f.hint {
                    title(format!("{at}.hint"), hint);
                }
                for (n, v) in f.values.iter().enumerate() {
                    title(format!("{at}.values.{n}.title"), &v.title);
                }
            }
        }
        if let Some(note) = &self.access_note {
            title("access_note".into(), note);
        }
        if let Some(s) = &self.sign_ins {
            for (id, text) in [
                ("title", &s.title),
                ("place", &s.place),
                ("user", &s.user),
                ("secret", &s.secret),
            ] {
                title(format!("sign_ins.{id}"), text);
            }
            if let Some(hint) = &s.hint {
                title("sign_ins.hint".into(), hint);
            }
        }
        for (i, k) in self.resource_kinds.iter().enumerate() {
            title(format!("resource_kinds.{i}.title"), &k.title);
        }
        for (i, a) in self.actions.iter().enumerate() {
            title(format!("actions.{i}.title"), &a.title);
            if let Some(text) = &a.confirm {
                title(format!("actions.{i}.confirm"), text);
            }
        }
        for (i, f) in self.facets.iter().enumerate() {
            title(format!("facets.{i}.title"), &f.title);
            for (j, v) in f.values.iter().enumerate() {
                title(format!("facets.{i}.values.{j}.title"), &v.title);
            }
        }
        for (i, s) in self.streams.iter().enumerate() {
            title(format!("streams.{i}.title"), &s.title);
        }
        for (i, m) in self.metrics.iter().enumerate() {
            title(format!("metrics.{i}.title"), &m.title);
        }
        for (i, r) in self.run_types.iter().enumerate() {
            title(format!("run_types.{i}.title"), &r.title);
            field_titles(&mut title, &format!("run_types.{i}"), &r.fields);
        }
        for (i, a) in self.actions.iter().enumerate() {
            field_titles(&mut title, &format!("actions.{i}"), &a.fields);
        }
        for (i, f) in self.files.iter().enumerate() {
            title(format!("files.{i}.title"), &f.title);
            field_titles(&mut title, &format!("files.{i}"), &f.fields);
        }
        ids(
            &mut out,
            "connection_kinds",
            self.connection_kinds.iter().map(|k| k.id.as_str()),
        );
        ids(
            &mut out,
            "resource_kinds",
            self.resource_kinds.iter().map(|k| k.id.as_str()),
        );
        ids(
            &mut out,
            "actions",
            self.actions.iter().map(|a| a.id.as_str()),
        );
        ids(
            &mut out,
            "facets",
            self.facets.iter().map(|f| f.id.as_str()),
        );
        ids(
            &mut out,
            "streams",
            self.streams.iter().map(|s| s.id.as_str()),
        );
        ids(
            &mut out,
            "metrics",
            self.metrics.iter().map(|m| m.id.as_str()),
        );
        for (i, k) in self
            .connection_kinds
            .iter()
            .take(MAX_KIND_ENTRIES)
            .enumerate()
        {
            let at = format!("connection_kinds.{i}.fields");
            if k.fields.len() > MAX_CONNECTION_FIELDS {
                out.push((at.clone(), format!("at most {MAX_CONNECTION_FIELDS}")));
            }
            ids(&mut out, &at, k.fields.iter().map(|f| f.id.as_str()));
            for (j, f) in k.fields.iter().take(MAX_CONNECTION_FIELDS).enumerate() {
                let choice = f.kind == ConnectionFieldKind::Choice;
                if choice == f.values.is_empty() {
                    out.push((
                        format!("{at}.{j}.values"),
                        "a choice has values, other fields have none".into(),
                    ));
                }
                ids(
                    &mut out,
                    &format!("{at}.{j}.values"),
                    f.values.iter().map(|v| v.id.as_str()),
                );
            }
        }
        ids(
            &mut out,
            "run_types",
            self.run_types.iter().map(|r| r.id.as_str()),
        );
        for (i, r) in self.run_types.iter().take(MAX_KIND_ENTRIES).enumerate() {
            let at = format!("run_types.{i}");
            field_problems(&mut out, &at, &r.fields, MAX_RUN_FIELDS);
            if !r.classes.contains(&ServiceClass::Execute)
                || r.classes.len() > ServiceClass::ALL.len()
            {
                out.push((
                    format!("{at}.classes"),
                    "starting something runs code: name execute, and whatever else it does".into(),
                ));
            }
        }
        let signs_in = self
            .program
            .iter()
            .flat_map(|p| &p.commands)
            .any(|c| c.signs_in);
        if signs_in != self.sign_ins.is_some() {
            out.push((
                "sign_ins".into(),
                "goes together with a command that signs in".into(),
            ));
        }
        if let Some(program) = &self.program {
            program.problems(&mut out);
        } else if !self.run_types.is_empty() || self.actions.iter().any(|a| a.terminal) {
            out.push((
                "program".into(),
                "terminals and run types need the program they run".into(),
            ));
        }
        if self.metrics.len() > MAX_METRICS {
            out.push(("metrics".into(), format!("at most {MAX_METRICS}")));
        }
        let of = |list: &str, i: usize, kinds: &[String]| {
            if kinds.is_empty() || kinds.len() > MAX_KIND_ENTRIES {
                Some((
                    format!("{list}.{i}.kinds"),
                    format!("1 to {MAX_KIND_ENTRIES} resource kinds"),
                ))
            } else {
                let unknown = kinds.iter().find(|k| self.resource_kind(k).is_none())?;
                Some((
                    format!("{list}.{i}.kinds"),
                    format!("`{unknown}` is not a resource kind of this service"),
                ))
            }
        };
        for (i, s) in self.streams.iter().take(MAX_KIND_ENTRIES).enumerate() {
            out.extend(of("streams", i, &s.kinds));
        }
        for (i, m) in self.metrics.iter().take(MAX_KIND_ENTRIES).enumerate() {
            out.extend(of("metrics", i, &m.kinds));
        }
        if self.resource_kinds.is_empty() {
            out.push(("resource_kinds".into(), "a service has at least one".into()));
        }
        for (i, a) in self.actions.iter().take(MAX_KIND_ENTRIES).enumerate() {
            if a.kinds.is_empty() || a.kinds.len() > MAX_KIND_ENTRIES {
                out.push((
                    format!("actions.{i}.kinds"),
                    format!("1 to {MAX_KIND_ENTRIES} resource kinds"),
                ));
            } else if let Some(k) = a.kinds.iter().find(|k| self.resource_kind(k).is_none()) {
                out.push((
                    format!("actions.{i}.kinds"),
                    format!("`{k}` is not a resource kind of this service"),
                ));
            }
            if a.classes.is_empty() || a.classes.len() > ServiceClass::ALL.len() {
                out.push((
                    format!("actions.{i}.classes"),
                    "name what it does: inspect, operate, destroy or execute".into(),
                ));
            }
            if let Some(c) = a.may_need.iter().find(|c| a.classes.contains(c)) {
                out.push((
                    format!("actions.{i}.may_need"),
                    format!("it always needs to {}", c.label()),
                ));
            }
            if a.terminal && (!a.classes.contains(&ServiceClass::Execute) || a.max_nodes != 1) {
                out.push((
                    format!("actions.{i}.terminal"),
                    "a terminal needs execute and opens in one resource at a time".into(),
                ));
            }
            if a.placement.len() > 3 {
                out.push((
                    format!("actions.{i}.placement"),
                    "a place is listed twice".into(),
                ));
            }
            field_problems(
                &mut out,
                &format!("actions.{i}"),
                &a.fields,
                MAX_ACTION_FIELDS,
            );
            if a.max_nodes == 0 || a.max_nodes > MAX_ACTION_NODES {
                out.push((
                    format!("actions.{i}.max_nodes"),
                    format!("1 to {MAX_ACTION_NODES}"),
                ));
            }
        }
        ids(&mut out, "files", self.files.iter().map(|f| f.id.as_str()));
        for (i, f) in self.files.iter().take(MAX_KIND_ENTRIES).enumerate() {
            let at = format!("files.{i}");
            field_problems(&mut out, &at, &f.fields, MAX_ACTION_FIELDS);
            for (list, names) in [("names", &f.names), ("with", &f.with)] {
                let sound = names.len() <= MAX_FILE_NAMES
                    && names.iter().all(|n| {
                        one_line(n, 64) && !n.contains(['/', '\\', ':']) && *n != "." && *n != ".."
                    });
                if !sound || (list == "names" && names.is_empty()) {
                    out.push((
                        format!("{at}.{list}"),
                        format!("1 to {MAX_FILE_NAMES} names of files, without a folder"),
                    ));
                }
            }
            let patterns = f.every.len() <= MAX_FILE_NAMES
                && f.every.iter().all(|p| {
                    one_line(p, 64)
                        && p.len() > 1
                        && p.matches('*').count() == 1
                        && !p.contains(['/', '\\', ':'])
                });
            if !patterns {
                out.push((
                    format!("{at}.every"),
                    format!("at most {MAX_FILE_NAMES} names with one `*`, without a folder"),
                ));
            }
            if let Some(field) = &f.with_field
                && f.field(field).is_none_or(|f| f.kind != RunFieldKind::Files)
            {
                out.push((
                    format!("{at}.with_field"),
                    "one of its fields, of kind `files`".into(),
                ));
            }
        }
        for (i, f) in self.facets.iter().take(MAX_KIND_ENTRIES).enumerate() {
            if f.values.is_empty() {
                out.push((format!("facets.{i}.values"), "at least one value".into()));
            }
            ids(
                &mut out,
                &format!("facets.{i}.values"),
                f.values.iter().map(|v| v.id.as_str()),
            );
        }
        out
    }

    /// Drop what this kind does not declare from a filter and bound it.
    pub fn clean_filter(&self, mut filter: ServiceFilter) -> ServiceFilter {
        filter.text = clean(&filter.text, MAX_FILTER_TEXT, &mut false);
        filter.facets.retain(|id, value| {
            self.facets
                .iter()
                .any(|f| f.id == *id && f.values.iter().any(|v| v.id == *value))
        });
        filter
    }
}

/// Each id is sound and used once.
fn ids<'a>(out: &mut Vec<(String, String)>, field: &str, all: impl Iterator<Item = &'a str>) {
    let mut seen = BTreeSet::new();
    for (i, id) in all.enumerate() {
        if i == MAX_KIND_ENTRIES {
            out.push((field.into(), format!("at most {MAX_KIND_ENTRIES} entries")));
            return;
        }
        if !valid_service_local_id(id) {
            out.push((
                format!("{field}.{i}.id"),
                "ids use lowercase letters, digits, `-` and `_`, at most 64".into(),
            ));
        } else if !seen.insert(id) {
            out.push((format!("{field}.{i}.id"), format!("`{id}` is used twice")));
        }
    }
}

fn field_titles(title: &mut impl FnMut(String, &str), of: &str, fields: &[ServiceRunField]) {
    for (j, f) in fields.iter().enumerate() {
        let at = format!("{of}.fields.{j}");
        title(format!("{at}.title"), &f.title);
        if let Some(hint) = &f.hint {
            title(format!("{at}.hint"), hint);
        }
        for (n, v) in f.values.iter().enumerate() {
            title(format!("{at}.values.{n}.title"), &v.title);
        }
    }
}

fn field_problems(
    out: &mut Vec<(String, String)>,
    of: &str,
    fields: &[ServiceRunField],
    most: usize,
) {
    let at = format!("{of}.fields");
    if fields.len() > most {
        out.push((at.clone(), format!("at most {most}")));
    }
    ids(out, &at, fields.iter().map(|f| f.id.as_str()));
    for (j, f) in fields.iter().take(most).enumerate() {
        if (f.kind == RunFieldKind::Choice) == f.values.is_empty() {
            out.push((
                format!("{at}.{j}.values"),
                "a choice has values, other fields have none".into(),
            ));
        }
        ids(
            out,
            &format!("{at}.{j}.values"),
            f.values.iter().map(|v| v.id.as_str()),
        );
    }
}

/// `[a-z0-9_-]`, 1 to 64 bytes.
pub fn valid_service_local_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

/// Characters that reorder text and could make it read as something else.
pub fn reorders_text(c: char) -> bool {
    reorders(c)
}

/// Characters a reader does not see, or that change how others are shown:
/// Unicode's `Default_Ignorable_Code_Point` and its format characters
/// (`Cf`), and the blank ones that are neither.
pub fn invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
        | '\u{890}' | '\u{891}' | '\u{8e2}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}'
        | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

fn reorders(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn one_line(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text.chars().any(|c| c.is_control() || reorders(c))
}

/// One line of plain text of at most `max` characters; `cut` is set when
/// something was removed.
fn clean(text: &str, max: usize, cut: &mut bool) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut n = 0;
    for c in text.chars() {
        if c.is_control() || reorders(c) {
            *cut = true;
        } else if n == max {
            *cut = true;
            break;
        } else {
            out.push(c);
            n += 1;
        }
    }
    out
}

/// Text that keeps its line breaks and tabs, of at most `max` bytes.
fn clean_lines(text: &str, max: usize, cut: &mut bool) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for c in text.chars() {
        if (c.is_control() && !matches!(c, '\n' | '\t')) || reorders(c) {
            // A carriage return before a line feed is no loss.
            *cut |= c != '\r';
        } else if out.len() + c.len_utf8() > max {
            *cut = true;
            break;
        } else {
            out.push(c);
        }
    }
    out
}

fn clean_cell(cell: &mut Cell, cut: &mut bool) {
    match cell {
        Cell::Text(s) | Cell::Badge(s) | Cell::Path(s) => *s = clean(s, MAX_SERVICE_TEXT, cut),
        Cell::Icon(s) => {
            if !valid_service_local_id(s) {
                *cell = Cell::Text(String::new());
                *cut = true;
            }
        }
        Cell::Number(n) if !n.is_finite() => {
            *cell = Cell::Text(String::new());
            *cut = true;
        }
        Cell::Number(_) | Cell::Timestamp(_) => {}
    }
}

/// Bound and clean nodes from a provider: undeclared kinds and repeated
/// ids are dropped, text is cut to its limit. Returns whether anything was
/// dropped or cut.
pub fn bound_nodes(nodes: &mut Vec<ResourceNode>, kind: &ServiceKindDescriptor) -> bool {
    let mut cut = nodes.len() > MAX_SERVICE_PAGE;
    nodes.truncate(MAX_SERVICE_PAGE);
    let mut seen = BTreeSet::new();
    nodes.retain(|n| {
        let keep = kind.resource_kind(&n.kind).is_some() && seen.insert(n.id.clone());
        cut |= !keep;
        keep
    });
    for n in nodes {
        n.label = clean(&n.label, MAX_SERVICE_TEXT, &mut cut);
        if n.label.trim().is_empty() {
            n.label = clean(n.id.as_str(), MAX_SERVICE_TEXT, &mut cut);
        }
        if let Some(d) = &mut n.description {
            *d = clean(d, MAX_SERVICE_TEXT, &mut cut);
        }
        if let Some(s) = &mut n.status {
            s.label = clean(&s.label, MAX_SERVICE_TEXT, &mut cut);
        }
        cut |= n.cells.len() > MAX_SERVICE_CELLS;
        n.cells.truncate(MAX_SERVICE_CELLS);
        for cell in &mut n.cells {
            clean_cell(cell, &mut cut);
        }
        n.file = n
            .file
            .take()
            .filter(|f| f.len() <= MAX_NODE_ID && !f.chars().any(char::is_control));
    }
    cut
}

impl ActionNeeds {
    /// Bound and clean what a provider says. What does not fit is counted.
    pub fn bound(&mut self) {
        bound_changes(&mut self.changes);
    }
}

fn bound_changes(changes: &mut Vec<String>) {
    let more = changes.len().saturating_sub(MAX_ACTION_CHANGES);
    changes.truncate(MAX_ACTION_CHANGES);
    for line in changes.iter_mut() {
        *line = clean(line, MAX_SERVICE_TEXT, &mut false);
    }
    if more > 0 {
        changes.push(format!("And {more} more."));
    }
}

impl ChildrenPage {
    /// [`bound_nodes`] for a page; a cursor that is too long ends the list.
    pub fn bound(&mut self, kind: &ServiceKindDescriptor) -> bool {
        let mut cut = bound_nodes(&mut self.nodes, kind);
        if self
            .next
            .as_ref()
            .is_some_and(|n| n.len() > MAX_SERVICE_CURSOR)
        {
            self.next = None;
            cut = true;
        }
        cut
    }
}

/// One line of a form. The value of a sensitive field is never printed by
/// `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailField {
    pub key: String,
    pub value: String,
    /// Shown only after the person asks to see it.
    #[serde(default)]
    pub sensitive: bool,
}

impl fmt::Debug for DetailField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.sensitive {
            "<sensitive>"
        } else {
            &self.value
        };
        f.debug_struct("DetailField")
            .field("key", &self.key)
            .field("value", &value)
            .field("sensitive", &self.sensitive)
            .finish()
    }
}

/// A part of a detail, drawn by the host's own components.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DetailSection {
    Fields {
        title: String,
        rows: Vec<DetailField>,
    },
    Table {
        title: String,
        columns: Vec<String>,
        rows: Vec<Vec<Cell>>,
    },
    Text {
        title: String,
        text: String,
    },
    /// Rendered as text-safe Markdown: no HTML, no images, no programs.
    Markdown {
        title: String,
        text: String,
    },
}

/// What a resource is, in full.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub title: String,
    pub sections: Vec<DetailSection>,
    /// Something was left out to fit the limits. Set by the host.
    #[serde(default)]
    pub truncated: bool,
}

impl Detail {
    /// Bound and clean a detail from a provider.
    pub fn bound(&mut self) {
        let mut cut = self.sections.len() > MAX_DETAIL_SECTIONS;
        self.sections.truncate(MAX_DETAIL_SECTIONS);
        self.title = clean(&self.title, MAX_SERVICE_TEXT, &mut cut);
        let mut rows_left = MAX_DETAIL_ROWS;
        let mut bytes = MAX_DETAIL_BYTES;
        for section in &mut self.sections {
            match section {
                DetailSection::Fields { title, rows } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    cut |= rows.len() > rows_left;
                    rows.truncate(rows_left);
                    rows_left -= rows.len();
                    for r in rows {
                        r.key = clean(&r.key, MAX_SERVICE_TEXT, &mut cut);
                        r.value = clean_lines(&r.value, bytes, &mut cut);
                        bytes = bytes.saturating_sub(r.key.len() + r.value.len());
                    }
                }
                DetailSection::Table {
                    title,
                    columns,
                    rows,
                } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    cut |= columns.len() > MAX_SERVICE_CELLS + 1;
                    columns.truncate(MAX_SERVICE_CELLS + 1);
                    for c in columns.iter_mut() {
                        *c = clean(c, MAX_SERVICE_TEXT, &mut cut);
                    }
                    cut |= rows.len() > rows_left;
                    rows.truncate(rows_left);
                    let mut kept = 0;
                    for row in rows.iter_mut() {
                        cut |= row.len() > columns.len();
                        row.truncate(columns.len());
                        let mut size = 0;
                        for cell in row {
                            clean_cell(cell, &mut cut);
                            size += match cell {
                                Cell::Text(s) | Cell::Badge(s) | Cell::Path(s) | Cell::Icon(s) => {
                                    s.len()
                                }
                                Cell::Number(_) | Cell::Timestamp(_) => 8,
                            };
                        }
                        if size > bytes {
                            cut = true;
                            break;
                        }
                        bytes -= size;
                        kept += 1;
                    }
                    rows.truncate(kept);
                    rows_left -= kept;
                }
                DetailSection::Text { title, text } | DetailSection::Markdown { title, text } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    *text = clean_lines(text, bytes, &mut cut);
                    bytes -= text.len();
                }
            }
        }
        self.truncated |= cut;
    }
}

/// How an operation the provider carried out ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OperationEnd {
    Completed {
        #[serde(default)]
        message: String,
    },
    /// Only Sorite's own part was stopped; the service was not asked and
    /// may carry on.
    CancelledLocally,
    /// The service was asked to stop.
    CancelRequested,
    /// Nobody knows whether it happened.
    Uncertain { reason: String },
}

/// The one-line text of an operation: cleaned and cut.
pub fn service_line(text: &str) -> String {
    clean(text, MAX_SERVICE_TEXT, &mut false)
}
