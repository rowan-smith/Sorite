//! Language server launch descriptions.

use std::path::PathBuf;

/// How to launch a language server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Stable id, e.g. `rust-analyzer`. One server instance runs per
    /// workspace root and id.
    pub id: String,
    pub command: PathBuf,
    /// Arguments. `{data}` in one is replaced by the host with a folder
    /// private to this server and workspace folder, under the user's
    /// configuration (JDT LS keeps its index there), never in the
    /// workspace.
    pub args: Vec<String>,
    /// Answers to the server's `workspace/configuration` requests, by
    /// dotted section (`python` answers both `python` and
    /// `python.analysis`). `None`: every section is `null`.
    pub settings: Option<serde_json::Value>,
    /// Prefixes of environment variables the server needs from the IDE's
    /// environment (for example `CARGO_` for rust-analyzer), passed on
    /// besides the minimal set the process supervisor always passes.
    /// Variables that look like secrets are never passed.
    pub inherit_env: Vec<String>,
    /// Tool ids (from the probes) of runtimes the server itself needs,
    /// such as `node` for Pyright or `dotnet-runtime` for csharp-ls. The
    /// host resolves each through the toolchain service, independent of
    /// any project's choice, and fills [`Self::env`]. An entry may carry
    /// a minimum version (`java>=21` for JDT LS).
    pub runtimes: Vec<String>,
    /// Variables set for the server process only (`PATH` with the
    /// runtimes' folders first, `DOTNET_ROOT`…). Filled by the host from
    /// [`Self::runtimes`]; never passed to project tasks.
    pub env: Vec<(String, String)>,
    /// Which of [`Self::runtimes`] this machine lacks, as a sentence that
    /// is added when the server fails (contract 3.36). Filled by the host.
    pub runtime_gap: Option<String>,
    /// `initializationOptions` sent in `initialize`, as data (a declared
    /// adapter's options, PF-014). `None` sends none.
    pub initialization_options: Option<serde_json::Value>,
    /// The identity of the program the user approved
    /// ([`ide_process::ExecutableIdentity`] text), for a program a
    /// manifest declared. The host refuses to start or restart the server
    /// when the program no longer matches. `None` for compiled-in servers.
    pub approved: Option<String>,
    /// Server-specific commands the editor carries out itself (code lens
    /// commands such as `rust-analyzer.showReferences`), announced in
    /// `initialize` as `experimental.commands.commands`. Some servers
    /// leave out lenses whose command the client does not list. Filled by
    /// the host from the provider; never a generic "run any command".
    pub client_commands: Vec<String>,
    /// What the server is told once initialised, and what it says when its
    /// project is loaded (contract 3.25). `None` for servers that find
    /// their project themselves.
    pub startup: Option<ServerStartup>,
    /// How Sorite tells that the server's answers cover the whole project
    /// (semantic readiness), as distinct from its process running
    /// (contract 3.29). Refactoring plans are only made from answers given
    /// while the server was ready; [`ServerReadiness::Unknown`] refuses
    /// them.
    pub readiness: ServerReadiness,
    /// The check this server starts when a document is saved and leaves
    /// some problems to (contract 3.31). `None`: it reports everything it
    /// finds from the text it was sent.
    pub save_check: Option<SaveCheck>,
}

/// A check a language server runs on the saved files, apart from its own
/// analysis: rust-analyzer leaves most type and name errors to `cargo
/// check`. Until it has run on the current text, an absence of problems
/// says little (contract 3.31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveCheck {
    /// What it is called, for a person or an agent: `cargo check`.
    pub name: String,
    /// How the tokens of the work-done progress (`$/progress`) it is
    /// reported with start. It covers a save once it began after the save
    /// and has ended.
    pub progress: String,
}

/// The project a server loads for a file, by the path of what defines it
/// (clangd: the nearest compile database). `None` when nothing does. Runs
/// when a file opens, so it only looks at a few files; it starts nothing.
#[derive(Debug, Clone, Copy)]
pub struct ProjectOf(pub fn(&std::path::Path) -> Option<PathBuf>);

impl PartialEq for ProjectOf {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

impl Eq for ProjectOf {}

/// How a server says that its project is loaded and indexed, so that its
/// answers are complete (contract 3.29). A process that answers requests is
/// not a server whose index is complete: rust-analyzer answers a rename
/// while it is still indexing, from the files it has read so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ServerReadiness {
    /// Nothing says so: answers may be incomplete at any time, and
    /// refactoring plans are refused.
    #[default]
    Unknown,
    /// Complete once the server runs (after [`ServerStartup::ready`] where
    /// declared): the server loads what a request needs before answering
    /// it. Declared per server with the evidence in its provider.
    Running,
    /// A notification says whether it is busy: the value at `pointer` (a
    /// JSON pointer into the parameters) is one of `ready` or one of
    /// `busy`; other values change nothing. Busy until the first ready
    /// value. `capability` is announced in the client's `experimental`
    /// capabilities when the server only sends the notification to
    /// clients that ask (rust-analyzer's `serverStatusNotification`).
    Status {
        method: String,
        pointer: String,
        ready: Vec<serde_json::Value>,
        busy: Vec<serde_json::Value>,
        capability: Option<String>,
    },
    /// Busy while a work-done progress (`$/progress`) whose title starts
    /// with one of `titles` is running. With `first`, also busy until one
    /// such progress has ended (a server that always reports loading its
    /// project, which a request could otherwise overtake). `project` names
    /// the project a file belongs to, for a server that loads a further
    /// project only when its first file opens and can answer before it
    /// says so: busy from that opening until a progress that began, or
    /// took on more work, after it has ended (contract 3.49).
    Progress {
        titles: Vec<String>,
        first: bool,
        project: Option<ProjectOf>,
    },
    /// Busy until a notification `method` whose string at `pointer`
    /// matches one of `patterns` (`*` stands for any text), for a server
    /// that only says so in a message: Pyright logs "Found N source files"
    /// once it has listed the project, and answers from an empty program
    /// before that. The message still reaches the output log. Contract
    /// 3.30.
    Message {
        method: String,
        pointer: String,
        patterns: Vec<String>,
    },
}

/// Code of Sorite's that runs inside a language server and answers what
/// the protocol has no request for (ADR 0108 stage 2). It is loaded on
/// first use, asked for its versions before anything else, and not used
/// when one of them is not exactly what is named here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerExtension {
    /// Shown to a person and named as the source of its facts.
    pub id: String,
    /// The file's name in the host's folder of server extensions.
    pub file: String,
    /// Where it is, filled by the host; `None` when it is not installed.
    /// Never a path from the workspace.
    pub path: Option<PathBuf>,
    /// The one version of the extension this provider works with.
    pub version: String,
    /// The versions of the server it was tested with.
    pub servers: Vec<String>,
    /// The message contract both sides speak.
    pub contract: u32,
    /// The handler that says the versions, and the one that reads the
    /// queries of a document ([`crate::queries`]).
    pub hello: String,
    pub queries: String,
}

/// Opening a project on a server that does not find one itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerStartup {
    /// Notifications sent right after `initialized`, in order: method and
    /// parameters (for example `solution/open` with the solution's URI).
    pub notify: Vec<(String, serde_json::Value)>,
    /// The notification the server sends when its project is loaded. Until
    /// it arrives the service counts as starting: no document is opened on
    /// it, requests a person made wait, and nothing is answered from a
    /// partly loaded project. `None`: ready once initialised.
    pub ready: Option<String>,
    /// Sorite's own extension for this server (contract 3.27), loaded into
    /// its process the first time something needs it. `None` for servers
    /// without one.
    pub extension: Option<ServerExtension>,
    /// Answer for one build of a file that several builds compile
    /// (contract 3.38): a C# file under two target frameworks. `None`
    /// leaves the server's default. A change needs no restart.
    pub context: Option<DocumentContexts>,
}

/// How a server that loads a file in several builds is asked for one of
/// them. The names are the server's own, so a provider sets this only for
/// a server it was measured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentContexts {
    /// The request that lists a file's builds, and the parameter that names
    /// the file.
    pub list: String,
    pub parameter: String,
    /// Where the answer holds the list, and each build's name in it.
    pub items: String,
    pub label: String,
    /// The member of a request's `textDocument` that carries a listed
    /// build, unchanged.
    pub member: String,
    /// The name of the build to answer for. A file that has no build of
    /// this name is answered with the server's default.
    pub wanted: String,
}

impl ServerConfig {
    /// This configuration without what can change while the process runs.
    pub fn launch_only(&self) -> ServerConfig {
        let mut config = self.clone();
        if let Some(startup) = &mut config.startup {
            startup.context = None;
        }
        config
    }

    /// A server started as `command args...`, with no settings. Named
    /// configurations (rust-analyzer, csharp-ls, Pyright) live in their
    /// ecosystem crates.
    pub fn new(id: &str, command: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            id: id.to_owned(),
            command: command.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ServerReadiness::Unknown,
        }
    }

    /// The same server, needing these runtimes ([`Self::runtimes`]).
    pub fn needing(mut self, runtimes: &[&str]) -> Self {
        self.runtimes = runtimes.iter().map(|r| (*r).to_owned()).collect();
        self
    }

    /// The same server, with this readiness ([`Self::readiness`]).
    pub fn ready_when(mut self, readiness: ServerReadiness) -> Self {
        self.readiness = readiness;
        self
    }

    /// The same server, with the check it runs after a save
    /// ([`Self::save_check`]).
    pub fn checking_saves(mut self, name: &str, progress: &str) -> Self {
        self.save_check = Some(SaveCheck {
            name: name.to_owned(),
            progress: progress.to_owned(),
        });
        self
    }

    /// The same server, passing on variables with these prefixes
    /// ([`Self::inherit_env`]).
    pub fn inheriting(mut self, prefixes: &[&str]) -> Self {
        self.inherit_env = prefixes.iter().map(|p| (*p).to_owned()).collect();
        self
    }
}
