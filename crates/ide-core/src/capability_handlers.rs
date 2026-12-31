//! The built-in capabilities (PF-009): every AI tool, the read-only
//! queries features share, and the context sources, registered at start.
//!
//! This table is the input to the registry, read once by
//! [`crate::capabilities::CapabilityState::builtin`]; nothing else reads
//! it. The tool list a model sees, the queries a caller may make and the
//! context sources collection asks are the registry's entries.
//!
//! Tool ids, descriptions, schemas and limits are exactly those of the tool
//! set before PF-009 (the snapshot test `tests/fixtures/tool-specs.json`
//! is the oracle). Classes are assigned here by the host.

use ide_ai::tools::{ToolLimits, Validator, limits, path_schema, validate};
use ide_contracts::{
    AccessClass, CapabilityDescriptor, ContextRole, ContractId, CostHints, Origin, Privilege,
    Sensitivity,
};
use serde_json::{Value, json};

use crate::Ide;
use crate::ai_tools;
use crate::capabilities::{
    Capability, CapabilityHandler, EstimateFn, FetchFn, NativeCapability, StartFn, budget,
};

const KIB: usize = 1024;

/// The contract every built-in query and tool is registered under.
const QUERY_CONTRACT: &str = "sorite.capability.query";
/// The contract of context sources.
const CONTEXT_CONTRACT: &str = "sorite.capability.context";

struct Tool {
    id: &'static str,
    description: &'static str,
    input_schema: Value,
    output: &'static str,
    class: AccessClass,
    limits: ToolLimits,
    cost: CostHints,
    validate: Validator,
    start: StartFn,
}

fn contract(id: &str) -> ContractId {
    ContractId::parse(id).expect("built-in contract id")
}

fn entry(t: Tool, offered: bool) -> Capability {
    Capability {
        descriptor: CapabilityDescriptor {
            id: t.id.into(),
            version: 1,
            contract: contract(QUERY_CONTRACT),
            description: t.description.into(),
            output: t.output.into(),
            input_schema: t.input_schema,
            class: t.class,
            cost: t.cost,
            limits: budget(
                t.limits.max_input_bytes,
                t.limits.max_output_bytes,
                u32::try_from(t.limits.max_items).unwrap_or(u32::MAX),
                t.limits.timeout,
            ),
            origin: Origin::BuiltIn,
            tool: offered,
            context: None,
        },
        handler: CapabilityHandler::Native(NativeCapability::Query {
            owner: "ai-tools",
            validate: t.validate,
            start: t.start,
        }),
    }
}

/// An entry offered to models as a tool.
fn tool(t: Tool) -> Capability {
    entry(t, true)
}

/// A read-only query for any caller with access, not offered to models.
fn query(t: Tool) -> Capability {
    entry(t, false)
}

fn source(
    id: &'static str,
    description: &'static str,
    sensitivity: Sensitivity,
    priority: u8,
    fetch: FetchFn,
    estimate: EstimateFn,
) -> Capability {
    Capability {
        descriptor: CapabilityDescriptor {
            id: id.into(),
            version: 1,
            contract: contract(CONTEXT_CONTRACT),
            description: description.into(),
            output: "one piece of context with its provenance.".into(),
            input_schema: json!({"type": "object"}),
            class: AccessClass::Query(sensitivity),
            cost: CostHints {
                may_block: false,
                expected_bytes: 16 * KIB as u64,
            },
            limits: budget(KIB, 256 * KIB, 1, std::time::Duration::from_secs(2)),
            origin: Origin::BuiltIn,
            tool: false,
            context: Some(ContextRole { priority }),
        },
        handler: CapabilityHandler::Native(NativeCapability::Context {
            owner: "ai-context",
            fetch,
            estimate,
        }),
    }
}

/// Every built-in entry, in listing order: the tools (in the order models
/// have always seen them), then the shared queries, then context sources.
pub(crate) fn builtin() -> Vec<Capability> {
    let mut all = tools();
    all.extend(queries());
    all.extend(context_sources());
    all
}

fn tools() -> Vec<Capability> {
    let position = json!({
        "type": "object",
        "properties": {
            "path": path_schema(),
            "line": {"type": "integer", "minimum": 1},
            "column": {"type": "integer", "minimum": 1}
        },
        "required": ["path", "line", "column"],
        "additionalProperties": false
    });

    vec![
        tool(Tool {
            id: "sorite.read_range",
            description: "Read lines of a workspace file (at most 400 lines).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "start_line": {"type": "integer", "minimum": 1},
                    "end_line": {"type": "integer", "minimum": 1}
                },
                "required": ["path", "start_line", "end_line"],
                "additionalProperties": false
            }),
            output: "the numbered lines and the file's revision.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 64 * KIB, 400, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: (16 * KIB) as u64,
            },
            validate: validate::read_range,
            start: ai_tools::start_read_range,
        }),
        tool(Tool {
            id: "sorite.list_files",
            description: "List files under a workspace folder (ignored and secret files are left out).",
            input_schema: json!({
                "type": "object",
                "properties": {"folder": path_schema()},
                "additionalProperties": false
            }),
            output: "workspace-relative file paths.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 500, 5),
            cost: CostHints {
                may_block: true,
                expected_bytes: (8 * KIB) as u64,
            },
            validate: validate::list_files,
            start: ai_tools::start_list_files,
        }),
        tool(Tool {
            id: "sorite.search_text",
            description: "Search workspace files for literal text, in all of the workspace or below `folder`. Fast, and starts no language server. It matches text, not meaning: a same-named symbol matches too. Says when files were left out.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "minLength": 2, "maxLength": 200},
                    "folder": path_schema()
                },
                "required": ["query"],
                "additionalProperties": false
            }),
            output: "matching lines as path:line: text.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 32 * KIB, 200, 10),
            cost: CostHints {
                may_block: true,
                expected_bytes: (8 * KIB) as u64,
            },
            validate: validate::search_text,
            start: ai_tools::start_search_text,
        }),
        tool(Tool {
            id: "sorite.open_for_analysis",
            description: "Open a file for analysis without an editor tab, so definitions, references and diagnostics can answer about it. Uses the language server the editor uses and starts it if needed, which can take minutes in a large project: worth it when the answer must be right by meaning. For names, text and outlines use sorite.indexed_symbols, sorite.search_text and sorite.outline instead. With `wait`, answers once that server has read the project. `release` gives the file up; it is also given up when your run ends or it is not used for a while. A few files at a time.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "wait": {"type": "boolean"},
                    "release": {"type": "boolean"}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
            output: "whether the file is open, and what its language server can answer now.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 4 * KIB, 1, crate::tool_waits::WAITING_TOOL_SECONDS),
            cost: CostHints {
                may_block: true,
                expected_bytes: 512,
            },
            validate: validate::analysis,
            start: ai_tools::start_open_for_analysis,
        }),
        tool(Tool {
            id: "sorite.definitions",
            description: "Find the definition of the symbol at a position, by meaning, from the language server. Where a name is declared, sorite.indexed_symbols says without one. The file must be open: in the editor, or with sorite.open_for_analysis.",
            input_schema: position.clone(),
            output: "definition locations as path:line:column and the source line.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 16 * KIB, 50, 10),
            cost: CostHints {
                may_block: true,
                expected_bytes: (KIB) as u64,
            },
            validate: validate::position,
            start: ai_tools::start_definitions,
        }),
        tool(Tool {
            id: "sorite.references",
            description: "Find references to the symbol at a position, by meaning, from the language server; the answer says whether it is authoritative or incomplete. Covers the project that server loaded: a separate workspace or build elsewhere in the folder is not searched. The file must be open: in the editor, or with sorite.open_for_analysis.",
            input_schema: position,
            output: "reference locations as path:line:column and the source line.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 32 * KIB, 200, 10),
            cost: CostHints {
                may_block: true,
                expected_bytes: (4 * KIB) as u64,
            },
            validate: validate::position,
            start: ai_tools::start_references,
        }),
        tool(Tool {
            id: "sorite.diagnostics",
            description: "Current problems for one file or the whole folder. With `wait` and a `path`, answers once the language server has checked the file's current text.",
            input_schema: json!({
                "type": "object",
                "properties": {"path": path_schema(), "wait": {"type": "boolean"}},
                "additionalProperties": false
            }),
            output: "problems with severity, location and message.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 32 * KIB, 200, crate::tool_waits::WAITING_TOOL_SECONDS),
            cost: CostHints {
                may_block: true,
                expected_bytes: (4 * KIB) as u64,
            },
            validate: validate::optional_path,
            start: ai_tools::start_diagnostics,
        }),
        tool(Tool {
            id: "sorite.project_info",
            description: "The discovered projects, their targets and the configured tasks with their ids. Start here: `summary` gives one line a project and what each language server is doing (inactive, starting, indexing, ready), and starts none. Then ask with `project`: an id for all of it, or a path for the package there. After changing a project file, ask with `wait`: the project files are then read again first.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "wait": {"type": "boolean"},
                    "summary": {"type": "boolean"},
                    "project": {"type": "string"}
                },
                "additionalProperties": false
            }),
            output: "projects, targets and task ids.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 200, crate::tool_waits::WAITING_TOOL_SECONDS),
            cost: CostHints {
                may_block: true,
                expected_bytes: (4 * KIB) as u64,
            },
            validate: validate::projects,
            start: ai_tools::start_project_info,
        }),
        tool(Tool {
            id: "sorite.task_results",
            description: "Results of the most recent finished build, check and test runs.",
            input_schema: json!({"type": "object", "additionalProperties": false}),
            output: "exit status, problems, failed tests and output tails.",
            class: AccessClass::Query(Sensitivity::Runtime),
            limits: limits(KIB, 32 * KIB, 100, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: (8 * KIB) as u64,
            },
            validate: |d, a| validate::none(d, a, "latest task results"),
            start: ai_tools::start_task_results,
        }),
        tool(Tool {
            id: "sorite.debugger_snapshot",
            description: "The paused debugger's stack and safely readable values of the selected frame, and deterministic predictions. Needs the user's debugger permission.",
            input_schema: json!({"type": "object", "additionalProperties": false}),
            output: "observed stack and values, and predictions labelled as such.",
            class: AccessClass::Query(Sensitivity::Debugger),
            limits: limits(KIB, 32 * KIB, 200, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: (4 * KIB) as u64,
            },
            validate: |d, a| validate::none(d, a, "paused debugger"),
            start: ai_tools::start_debugger_snapshot,
        }),
        tool(Tool {
            id: "sorite.propose_edit",
            description: "Propose source changes for the user to review. Nothing changes unless the user applies them.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "explanation": {"type": "string"},
                    "evidence": {"type": "array", "items": {"type": "string"}},
                    "conflicts": {"type": "array", "items": {"type": "string"}},
                    "changes": {"type": "array", "items": {
                        "type": "object",
                        "properties": {
                            "path": path_schema(),
                            "revision": {"type": "string"},
                            "edits": {"type": "array", "items": {
                                "type": "object",
                                "properties": {
                                    "start_line": {"type": "integer"},
                                    "end_line": {"type": "integer"},
                                    "old_text": {"type": "string"},
                                    "new_text": {"type": "string"}
                                },
                                "required": ["start_line", "end_line", "old_text", "new_text"],
                                "additionalProperties": false
                            }}
                        },
                        "required": ["path", "revision", "edits"],
                        "additionalProperties": false
                    }},
                    "new_files": {"type": "array", "items": {
                        "type": "object",
                        "properties": {"path": path_schema(), "text": {"type": "string"}},
                        "required": ["path", "text"],
                        "additionalProperties": false
                    }}
                },
                "required": ["explanation"],
                "additionalProperties": false
            }),
            output: "whether the user applied or rejected the proposal.",
            class: AccessClass::Proposal,
            limits: limits(ide_ai::edit::MAX_PLAN_BYTES, 4 * KIB, 20, 5),
            cost: CostHints {
                may_block: true,
                expected_bytes: (KIB) as u64,
            },
            validate: validate::propose_edit,
            start: ai_tools::start_propose_edit,
        }),
        tool(Tool {
            id: "sorite.run_task",
            description: "Run a configured build, check or test task by its id, after the user approves it.",
            input_schema: json!({
                "type": "object",
                "properties": {"task_id": {"type": "string", "maxLength": 512}},
                "required": ["task_id"],
                "additionalProperties": false
            }),
            output: "the actual exit status, problems and test results.",
            class: AccessClass::Privileged(Privilege::Process),
            limits: limits(KIB, 32 * KIB, 100, 600),
            cost: CostHints {
                may_block: true,
                expected_bytes: (8 * KIB) as u64,
            },
            validate: validate::run_task,
            start: ai_tools::start_run_task,
        }),
    ]
}

fn queries() -> Vec<Capability> {
    let none = json!({"type": "object", "additionalProperties": false});
    let path = json!({
        "type": "object",
        "properties": {"path": path_schema()},
        "required": ["path"],
        "additionalProperties": false
    });
    vec![
        tool(Tool {
            id: "sorite.outline",
            description: "The outline of a file: its symbols, their kinds and lines. The file need not be open. Without a ready language server it comes from the file's syntax, at once, and says so.",
            input_schema: path.clone(),
            output: "symbols with kind and line, indented by nesting.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 500, 10),
            cost: CostHints {
                may_block: true,
                expected_bytes: 4 * KIB as u64,
            },
            validate: validate::required_path,
            start: ai_tools::start_outline,
        }),
        query(Tool {
            id: "sorite.workspace_symbols",
            description: "Symbols matching a query, from the running language servers; sorite.indexed_symbols answers without them. A search the person starts replaces it.",
            input_schema: json!({
                "type": "object",
                "properties": {"query": {"type": "string", "minLength": 1, "maxLength": 200}},
                "required": ["query"],
                "additionalProperties": false
            }),
            output: "symbols as name, kind and path:line.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 200, 10),
            cost: CostHints {
                may_block: true,
                expected_bytes: 8 * KIB as u64,
            },
            validate: validate::query,
            start: ai_tools::start_workspace_symbols,
        }),
        tool(Tool {
            id: "sorite.indexed_symbols",
            description: "Declarations named like the query, from Sorite's symbol index (every open folder, unsaved text included). Starts no language server; matches are by name, from syntax.",
            input_schema: json!({
                "type": "object",
                "properties": {"query": {"type": "string", "minLength": 1, "maxLength": 200}},
                "required": ["query"],
                "additionalProperties": false
            }),
            output: "declarations as kind, name, container and path:line.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 8 * KIB, ai_tools::MAX_DECLARATIONS, 10),
            cost: CostHints {
                may_block: false,
                expected_bytes: 2 * KIB as u64,
            },
            validate: validate::query,
            start: ai_tools::start_indexed_symbols,
        }),
        tool(Tool {
            id: "sorite.affected_tests",
            description: "The latest affected-tests suggestion for the current changes, with why each test was chosen (a heuristic, not a proof). Runs nothing.",
            input_schema: none.clone(),
            output: "changed files considered and suggested tests with their basis.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 300, 2),
            cost: CostHints {
                may_block: false,
                expected_bytes: 4 * KIB as u64,
            },
            validate: |d, a| validate::none(d, a, "affected tests"),
            start: ai_tools::start_affected_tests,
        }),
        tool(Tool {
            id: "sorite.framework_facts",
            description: "Framework facts of the last framework scan: endpoints, services, injections, entities and findings, each with its basis (compiler or convention).",
            input_schema: none.clone(),
            output: "facts grouped by kind with path:line and links.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 32 * KIB, 400, 2),
            cost: CostHints {
                may_block: false,
                expected_bytes: 8 * KIB as u64,
            },
            validate: |d, a| validate::none(d, a, "framework facts"),
            start: ai_tools::start_framework_facts,
        }),
        query(Tool {
            id: "sorite.vcs_status",
            description: "Version-control repositories of the workspace and their changed files.",
            input_schema: none.clone(),
            output: "each repository with its provider and changed paths with their status.",
            class: AccessClass::Query(Sensitivity::History),
            limits: limits(KIB, 32 * KIB, 500, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: 2 * KIB as u64,
            },
            validate: |d, a| validate::none(d, a, "version-control status"),
            start: ai_tools::start_vcs_status,
        }),
        query(Tool {
            id: "sorite.vcs_diff",
            description: "Changes of an open document against its version-control base.",
            input_schema: path,
            output: "hunks with their line ranges and base lines.",
            class: AccessClass::Query(Sensitivity::Content),
            limits: limits(KIB, 32 * KIB, 200, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: 4 * KIB as u64,
            },
            validate: validate::required_path,
            start: ai_tools::start_vcs_diff,
        }),
        query(Tool {
            id: "sorite.problem_counts",
            description: "How many errors and warnings the Problems view lists (its badge).",
            input_schema: none.clone(),
            output: "{count, level}: errors and warnings, and error when any is an error.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, KIB, 1, 2),
            cost: CostHints {
                may_block: false,
                expected_bytes: 64,
            },
            validate: |d, a| validate::none(d, a, "problem counts"),
            start: ai_tools::start_problem_counts,
        }),
        query(Tool {
            id: "sorite.toolchain_snapshot",
            description: "The tools resolved for the workspace (name and version or path).",
            input_schema: none,
            output: "one resolved tool per line.",
            class: AccessClass::Query(Sensitivity::Structure),
            limits: limits(KIB, 16 * KIB, 200, 5),
            cost: CostHints {
                may_block: false,
                expected_bytes: KIB as u64,
            },
            validate: |d, a| validate::none(d, a, "resolved tools"),
            start: ai_tools::start_toolchain_snapshot,
        }),
    ]
}

fn context_sources() -> Vec<Capability> {
    use Sensitivity::{Content, Debugger, History, Runtime, Structure};
    vec![
        source(
            "sorite.context.file",
            "A file the person attached.",
            Content,
            0,
            Ide::file_source,
            Ide::file_estimate,
        ),
        source(
            "sorite.context.selection",
            "The selection of an open document.",
            Content,
            1,
            Ide::selection_source,
            Ide::document_estimate,
        ),
        source(
            "sorite.context.document",
            "Lines of an open document around a line.",
            Content,
            1,
            Ide::document_source,
            Ide::document_estimate,
        ),
        source(
            "sorite.context.caret",
            "Lines around the caret, for inline suggestions.",
            Content,
            1,
            Ide::caret_source,
            Ide::document_estimate,
        ),
        source(
            "sorite.context.symbol",
            "The definition enclosing a line.",
            Content,
            2,
            Ide::symbol_source,
            Ide::document_estimate,
        ),
        source(
            "sorite.context.diagnostics",
            "Current problems.",
            Content,
            2,
            Ide::diagnostics_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.projects",
            "The discovered project graph.",
            Structure,
            2,
            Ide::projects_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.task_result",
            "The structured result of a task run.",
            Runtime,
            2,
            Ide::task_result_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.artifact",
            "An inspected compiled artifact or one of its virtual documents.",
            Content,
            2,
            Ide::artifact_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.debugger",
            "The paused debugger's state.",
            Debugger,
            2,
            Ide::debugger_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.vcs_changes",
            "Uncommitted changes.",
            Content,
            2,
            Ide::vcs_changes_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.vcs_history",
            "An opened version-control history view (no email addresses).",
            History,
            2,
            Ide::vcs_history_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.tests",
            "The latest test results and failing tests.",
            Runtime,
            2,
            Ide::tests_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.coverage",
            "A coverage result's totals and least-covered files.",
            Structure,
            2,
            Ide::coverage_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.profile",
            "A profile's summary and hottest functions, as sampled.",
            Runtime,
            2,
            Ide::profile_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.vcs_annotation",
            "Which revision last changed each line of an open document.",
            History,
            2,
            Ide::vcs_annotation_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.locations",
            "The definitions or references list the person opened.",
            Content,
            2,
            Ide::locations_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.symbol_documentation",
            "The language server's documentation of the hovered symbol.",
            Content,
            2,
            Ide::symbol_documentation_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.project_documentation",
            "A Markdown page of the open folders, or the list of pages.",
            Content,
            2,
            Ide::project_documentation_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.guidance",
            "Instructions, a skill or an agent definition the person reviewed and chose.",
            Content,
            0,
            Ide::guidance_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.dependencies",
            "A project's manifests, lockfiles and dependency graph.",
            Structure,
            2,
            Ide::dependencies_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.declaration",
            "The lines of a declaration the symbol index found.",
            Content,
            2,
            Ide::declaration_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.affected_tests",
            "The latest affected-tests suggestion, with why each test was chosen.",
            Structure,
            2,
            Ide::affected_tests_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.frameworks",
            "Framework facts of the last scan: routes, services, entities and findings.",
            Structure,
            2,
            Ide::frameworks_source,
            Ide::no_estimate,
        ),
        source(
            "sorite.context.search",
            "The results of the last Find in Files.",
            Content,
            3,
            Ide::search_source,
            Ide::no_estimate,
        ),
    ]
}
