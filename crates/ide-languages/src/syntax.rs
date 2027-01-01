//! Incremental syntax classification with Tree-sitter.
//!
//! Each open document with a grammar owns one [`SyntaxTree`]. Edits are
//! applied to the tree with `Tree::edit` and the document is re-parsed
//! incrementally, reading text directly from the rope (no full-document
//! copy). Highlights are queried only for the byte range the UI is about to
//! draw.

use std::ops::{ControlFlow, Range};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::lexical::LexicalLanguage;
use ide_language_api::embedded::{
    self, EmbeddedLimits, EmbeddedRegion, LiteralCodec, Provenance, RegionSource, SegmentKind,
    SourceMap, Target,
};
use ide_text::{AppliedChange, ByteTextPosition, Rope};
use tree_sitter::{
    InputEdit, Language, Node, ParseOptions, Parser, Point, Query, QueryCursor, StreamingIterator,
    Tree,
};

/// Documents larger than this are not parsed (plain rendering instead).
///
/// Measured: a Tree-sitter tree costs roughly 40 bytes of memory per source
/// byte and incremental reparses of very large flat files take tens of
/// milliseconds, so 1 MiB bounds one document's syntax state to ~40 MiB and
/// keeps typing within a frame. Lifting this needs background or
/// viewport-limited parsing (see the roadmap).
pub const MAX_SYNTAX_BYTES: usize = 1024 * 1024;

/// Upper bound on a single parse. Incremental re-parses of ordinary files
/// take far less; the bound protects the UI thread from pathological input.
pub const PARSE_BUDGET: Duration = Duration::from_millis(500);

/// Built-in grammars. Grammars are compiled into the binary; there is no
/// dynamic grammar loading in the MVP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrammarId {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    CSharp,
    Python,
    Java,
    C,
    Cpp,
    /// JSON and JSON with comments (one grammar; comments are flagged by
    /// the format checks for strict JSON).
    Json,
    Yaml,
    Toml,
    /// Markdown block structure (headings, lists, fences, quotes).
    Markdown,
}

impl GrammarId {
    pub const ALL: [GrammarId; 13] = [
        GrammarId::Rust,
        GrammarId::TypeScript,
        GrammarId::Tsx,
        GrammarId::JavaScript,
        GrammarId::CSharp,
        GrammarId::Python,
        GrammarId::Java,
        GrammarId::C,
        GrammarId::Cpp,
        GrammarId::Json,
        GrammarId::Yaml,
        GrammarId::Toml,
        GrammarId::Markdown,
    ];

    /// Parse a grammar reference used in extension manifests.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "rust" => Some(GrammarId::Rust),
            "typescript" => Some(GrammarId::TypeScript),
            "tsx" => Some(GrammarId::Tsx),
            "javascript" => Some(GrammarId::JavaScript),
            "c_sharp" => Some(GrammarId::CSharp),
            "python" => Some(GrammarId::Python),
            "java" => Some(GrammarId::Java),
            "c" => Some(GrammarId::C),
            "cpp" => Some(GrammarId::Cpp),
            "json" => Some(GrammarId::Json),
            "yaml" => Some(GrammarId::Yaml),
            "toml" => Some(GrammarId::Toml),
            "markdown" => Some(GrammarId::Markdown),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            GrammarId::Rust => "rust",
            GrammarId::TypeScript => "typescript",
            GrammarId::Tsx => "tsx",
            GrammarId::JavaScript => "javascript",
            GrammarId::CSharp => "c_sharp",
            GrammarId::Python => "python",
            GrammarId::Java => "java",
            GrammarId::C => "c",
            GrammarId::Cpp => "cpp",
            GrammarId::Json => "json",
            GrammarId::Yaml => "yaml",
            GrammarId::Toml => "toml",
            GrammarId::Markdown => "markdown",
        }
    }

    /// The tree-sitter language of this grammar.
    pub fn language(self) -> Language {
        self.load().0
    }

    /// Node kinds that name a definition (function, method, type), for
    /// finding the code that encloses a line.
    fn definition_kinds(self) -> &'static [&'static str] {
        match self {
            GrammarId::Rust => &[
                "function_item",
                "impl_item",
                "trait_item",
                "struct_item",
                "enum_item",
                "mod_item",
            ],
            GrammarId::Python => &["function_definition", "class_definition"],
            GrammarId::Java => &[
                "method_declaration",
                "constructor_declaration",
                "compact_constructor_declaration",
                "lambda_expression",
                "class_declaration",
                "record_declaration",
                "interface_declaration",
                "enum_declaration",
                "annotation_type_declaration",
            ],
            GrammarId::CSharp => &[
                "method_declaration",
                "constructor_declaration",
                "local_function_statement",
                "property_declaration",
                "class_declaration",
                "struct_declaration",
                "record_declaration",
                "interface_declaration",
            ],
            GrammarId::C => &["function_definition", "struct_specifier", "enum_specifier"],
            GrammarId::Cpp => &[
                "function_definition",
                "lambda_expression",
                "class_specifier",
                "struct_specifier",
                "enum_specifier",
                "namespace_definition",
                "template_declaration",
            ],
            GrammarId::TypeScript | GrammarId::Tsx | GrammarId::JavaScript => &[
                "function_declaration",
                "generator_function_declaration",
                "method_definition",
                "class_declaration",
                "interface_declaration",
            ],
            // Data and documents have no definitions to enclose code.
            GrammarId::Json | GrammarId::Yaml | GrammarId::Toml | GrammarId::Markdown => &[],
        }
    }

    fn load(self) -> (Language, String) {
        match self {
            GrammarId::Rust => (
                tree_sitter_rust::LANGUAGE.into(),
                tree_sitter_rust::HIGHLIGHTS_QUERY.to_owned(),
            ),
            // TypeScript queries extend the JavaScript ones; TypeScript-specific
            // patterns come first so they take precedence. The JavaScript
            // query opens with a catch-all `(identifier) @variable`, moved
            // to the end as for the grammars below (else function and
            // constructor names would show as variables).
            GrammarId::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                catch_all_last(&format!(
                    "{}\n{}",
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    tree_sitter_javascript::HIGHLIGHT_QUERY
                )),
            ),
            GrammarId::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                catch_all_last(&format!(
                    "{}\n{}\n{}",
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                    tree_sitter_javascript::HIGHLIGHT_QUERY
                )),
            ),
            GrammarId::JavaScript => (
                tree_sitter_javascript::LANGUAGE.into(),
                catch_all_last(&format!(
                    "{}\n{}",
                    tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                    tree_sitter_javascript::HIGHLIGHT_QUERY
                )),
            ),
            // These queries open with a catch-all `(identifier) @variable`
            // for editors where later patterns win; here the first match
            // wins, so the catch-all moves to the end.
            GrammarId::CSharp => (
                tree_sitter_c_sharp::LANGUAGE.into(),
                catch_all_last(tree_sitter_c_sharp::HIGHLIGHTS_QUERY),
            ),
            GrammarId::Python => (
                tree_sitter_python::LANGUAGE.into(),
                catch_all_last(tree_sitter_python::HIGHLIGHTS_QUERY),
            ),
            GrammarId::Java => (
                tree_sitter_java::LANGUAGE.into(),
                catch_all_last(tree_sitter_java::HIGHLIGHTS_QUERY),
            ),
            GrammarId::C => (
                tree_sitter_c::LANGUAGE.into(),
                catch_all_last(tree_sitter_c::HIGHLIGHT_QUERY),
            ),
            // The C++ query extends the C one; C++ patterns first.
            GrammarId::Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                catch_all_last(&format!(
                    "{}\n{}",
                    tree_sitter_cpp::HIGHLIGHT_QUERY,
                    tree_sitter_c::HIGHLIGHT_QUERY
                )),
            ),
            GrammarId::Json => (
                tree_sitter_json::LANGUAGE.into(),
                tree_sitter_json::HIGHLIGHTS_QUERY.to_owned(),
            ),
            GrammarId::Yaml => (
                tree_sitter_yaml::LANGUAGE.into(),
                tree_sitter_yaml::HIGHLIGHTS_QUERY.to_owned(),
            ),
            GrammarId::Toml => (
                tree_sitter_toml_ng::LANGUAGE.into(),
                tree_sitter_toml_ng::HIGHLIGHTS_QUERY.to_owned(),
            ),
            GrammarId::Markdown => (
                tree_sitter_md::LANGUAGE.into(),
                tree_sitter_md::HIGHLIGHT_QUERY_BLOCK.to_owned(),
            ),
        }
    }
}

/// Move a query's `(identifier) @variable` catch-all line to the end.
fn catch_all_last(query: &str) -> String {
    const CATCH_ALL: &str = "(identifier) @variable";
    let mut moved = false;
    let mut out: Vec<&str> = query
        .lines()
        .filter(|line| {
            let hit = !moved && line.trim() == CATCH_ALL;
            moved |= hit;
            !hit
        })
        .collect();
    if moved {
        out.push(CATCH_ALL);
    }
    out.join("\n")
}

/// Theme-independent syntax classes. Themes map classes to colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HighlightClass {
    Attribute,
    Comment,
    Constant,
    Constructor,
    Function,
    Keyword,
    Label,
    Number,
    Operator,
    Property,
    Punctuation,
    String,
    Escape,
    Tag,
    Type,
    Variable,
    VariableBuiltin,
    Macro,
    Module,
}

impl HighlightClass {
    pub const ALL: [HighlightClass; 19] = [
        HighlightClass::Attribute,
        HighlightClass::Comment,
        HighlightClass::Constant,
        HighlightClass::Constructor,
        HighlightClass::Function,
        HighlightClass::Keyword,
        HighlightClass::Label,
        HighlightClass::Number,
        HighlightClass::Operator,
        HighlightClass::Property,
        HighlightClass::Punctuation,
        HighlightClass::String,
        HighlightClass::Escape,
        HighlightClass::Tag,
        HighlightClass::Type,
        HighlightClass::Variable,
        HighlightClass::VariableBuiltin,
        HighlightClass::Macro,
        HighlightClass::Module,
    ];

    /// Theme key, e.g. `keyword`.
    pub fn key(self) -> &'static str {
        match self {
            HighlightClass::Attribute => "attribute",
            HighlightClass::Comment => "comment",
            HighlightClass::Constant => "constant",
            HighlightClass::Constructor => "constructor",
            HighlightClass::Function => "function",
            HighlightClass::Keyword => "keyword",
            HighlightClass::Label => "label",
            HighlightClass::Number => "number",
            HighlightClass::Operator => "operator",
            HighlightClass::Property => "property",
            HighlightClass::Punctuation => "punctuation",
            HighlightClass::String => "string",
            HighlightClass::Escape => "escape",
            HighlightClass::Tag => "tag",
            HighlightClass::Type => "type",
            HighlightClass::Variable => "variable",
            HighlightClass::VariableBuiltin => "variable.builtin",
            HighlightClass::Macro => "macro",
            HighlightClass::Module => "module",
        }
    }

    /// Map a Tree-sitter capture name (e.g. `function.method.builtin`) to a
    /// class by its longest known prefix.
    pub fn from_capture_name(name: &str) -> Option<Self> {
        let class = match name {
            n if n.starts_with("variable.builtin") || n == "variable.parameter.builtin" => {
                HighlightClass::VariableBuiltin
            }
            n if n.starts_with("attribute") => HighlightClass::Attribute,
            n if n.starts_with("comment") => HighlightClass::Comment,
            n if n.starts_with("constant.builtin") || n.starts_with("boolean") => {
                HighlightClass::Constant
            }
            n if n.starts_with("constant") => HighlightClass::Constant,
            n if n.starts_with("constructor") => HighlightClass::Constructor,
            n if n.starts_with("function.macro") => HighlightClass::Macro,
            n if n.starts_with("function") || n.starts_with("method") => HighlightClass::Function,
            n if n.starts_with("keyword")
                || n.starts_with("conditional")
                || n.starts_with("repeat") =>
            {
                HighlightClass::Keyword
            }
            n if n.starts_with("label") => HighlightClass::Label,
            n if n.starts_with("number") || n.starts_with("float") => HighlightClass::Number,
            n if n.starts_with("operator") => HighlightClass::Operator,
            n if n.starts_with("property") || n.starts_with("field") => HighlightClass::Property,
            n if n.starts_with("punctuation") => HighlightClass::Punctuation,
            // JSON keys, and Markdown headings, code, links and labels.
            n if n.starts_with("string.special.key") => HighlightClass::Property,
            n if n.starts_with("text.title") => HighlightClass::Keyword,
            n if n.starts_with("text.literal") => HighlightClass::String,
            n if n.starts_with("text.uri") => HighlightClass::Constant,
            n if n.starts_with("text.reference") => HighlightClass::Label,
            n if n.starts_with("string.escape") || n.starts_with("escape") => {
                HighlightClass::Escape
            }
            n if n.starts_with("string") || n.starts_with("character") => HighlightClass::String,
            n if n.starts_with("tag") => HighlightClass::Tag,
            n if n.starts_with("type") => HighlightClass::Type,
            n if n.starts_with("variable") || n.starts_with("parameter") => {
                HighlightClass::Variable
            }
            n if n.starts_with("module") || n.starts_with("namespace") => HighlightClass::Module,
            n if n.starts_with("embedded") => return None,
            _ => return None,
        };
        Some(class)
    }
}

/// A classified byte range. Spans returned by [`SyntaxTree::highlights`] do
/// not overlap and are sorted by start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub bytes: Range<usize>,
    pub class: HighlightClass,
}

#[derive(Debug, thiserror::Error)]
pub enum SyntaxError {
    #[error("grammar `{grammar}` is incompatible with the Tree-sitter runtime: {message}")]
    Incompatible {
        grammar: &'static str,
        message: String,
    },
    #[error("highlight query for `{grammar}` failed to compile: {message}")]
    Query {
        grammar: &'static str,
        message: String,
    },
}

struct CompiledGrammar {
    language: Language,
    query: Query,
    classes: Vec<Option<HighlightClass>>,
}

impl std::fmt::Debug for CompiledGrammar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledGrammar")
            .field("patterns", &self.query.pattern_count())
            .finish()
    }
}

type GrammarSlot = OnceLock<Result<CompiledGrammar, String>>;
static GRAMMARS: [GrammarSlot; GrammarId::ALL.len()] =
    [const { OnceLock::new() }; GrammarId::ALL.len()];

fn compile(language: Language, source: &str) -> Result<CompiledGrammar, String> {
    let mut probe = Parser::new();
    probe
        .set_language(&language)
        .map_err(|err| format!("incompatible: {err}"))?;
    let query = Query::new(&language, source).map_err(|err| format!("query: {err}"))?;
    let classes = query
        .capture_names()
        .iter()
        .map(|name| HighlightClass::from_capture_name(name))
        .collect();
    Ok(CompiledGrammar {
        language,
        query,
        classes,
    })
}

/// Compile a grammar's highlight query on first use and cache it for the
/// lifetime of the process. Grammars that are never used cost nothing.
fn compiled(id: GrammarId) -> Result<&'static CompiledGrammar, SyntaxError> {
    let slot = &GRAMMARS[id as usize];
    let result = slot.get_or_init(|| {
        let (language, source) = id.load();
        compile(language, &source)
    });
    result.as_ref().map_err(|message| {
        if let Some(rest) = message.strip_prefix("incompatible: ") {
            SyntaxError::Incompatible {
                grammar: id.name(),
                message: rest.to_owned(),
            }
        } else {
            SyntaxError::Query {
                grammar: id.name(),
                message: message.clone(),
            }
        }
    })
}

/// The coordinates of one change, without its text: what a syntax tree
/// (or a cache of highlights) needs to follow an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: ByteTextPosition,
    pub old_end_position: ByteTextPosition,
    pub new_end_position: ByteTextPosition,
}

impl From<&AppliedChange> for SyntaxEdit {
    fn from(change: &AppliedChange) -> Self {
        Self {
            start_byte: change.start_byte,
            old_end_byte: change.old_end_byte,
            new_end_byte: change.new_end_byte,
            start_position: change.start_position,
            old_end_position: change.old_end_position,
            new_end_position: change.new_end_position,
        }
    }
}

impl SyntaxEdit {
    /// Where a byte offset from before the edit ends up after it, or `None`
    /// if the byte was inside the replaced range.
    pub fn map_byte(&self, offset: usize) -> Option<usize> {
        if offset <= self.start_byte {
            Some(offset)
        } else if offset >= self.old_end_byte {
            Some(offset - self.old_end_byte + self.new_end_byte)
        } else {
            None
        }
    }
}

/// Most folds [`SyntaxTree::folds`] returns.
pub const MAX_SYNTAX_FOLDS: usize = 4096;
/// Most syntax nodes [`SyntaxTree::folds`] reads.
pub const MAX_FOLD_VISITS: usize = 500_000;

/// Node kinds that are imports, over the bundled grammars.
const IMPORT_KINDS: &[&str] = &[
    "use_declaration",
    "extern_crate_declaration",
    "import_statement",
    "import_from_statement",
    "future_import_statement",
    "import_declaration",
    "using_directive",
    "preproc_include",
];

/// What a syntax fold holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldKind {
    Comment,
    Imports,
    Region,
}

impl FoldKind {
    /// The language server protocol's name for the kind.
    pub fn lsp_name(self) -> &'static str {
        match self {
            FoldKind::Comment => "comment",
            FoldKind::Imports => "imports",
            FoldKind::Region => "region",
        }
    }

    /// The kind a server's folding range names, if one of these.
    pub fn from_lsp(name: &str) -> Option<Self> {
        Some(match name {
            "comment" => FoldKind::Comment,
            "imports" => FoldKind::Imports,
            "region" => FoldKind::Region,
            _ => return None,
        })
    }
}

/// One fold of [`SyntaxTree::folds`]: zero-based lines, the first staying
/// visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxFold {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: FoldKind,
}

/// The folds of one tree, and whether limits cut them short.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxFolds {
    pub folds: Vec<SyntaxFold>,
    pub truncated: bool,
}

/// Push a finished run of at least two lines.
fn close_run(run: &mut Option<(usize, usize)>, kind: FoldKind, out: &mut SyntaxFolds) {
    if let Some((start_line, end_line)) = run.take()
        && end_line > start_line
    {
        out.folds.push(SyntaxFold {
            start_line,
            end_line,
            kind,
        });
    }
}

/// Whether the comment or directive at `bytes` opens (`Some(true)`) or
/// closes (`Some(false)`) a region: `// region`, `#region`, `# region`,
/// `#pragma region`, `<!-- #region -->` and their `endregion` partners.
/// Only the first 128 bytes are read.
fn region_marker(rope: &Rope, bytes: Range<usize>) -> Option<bool> {
    let end = bytes.end.min(bytes.start + 128).min(rope.len_bytes());
    let start = bytes.start.min(end);
    let start_char = rope.byte_to_char(start);
    let end_char = rope.byte_to_char(end);
    let text: String = rope.slice(start_char..end_char).chars().collect();
    let body = text.trim_start_matches(|c: char| {
        matches!(c, '/' | '*' | '#' | '-' | '<' | '!' | ';' | '%') || c.is_whitespace()
    });
    let body = body.strip_prefix("pragma").map_or(body, str::trim_start);
    let body = body.trim_start_matches('#');
    let word: String = body
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    match word.to_ascii_lowercase().as_str() {
        "region" => Some(true),
        "endregion" => Some(false),
        _ => None,
    }
}

/// Syntax state for one document.
pub struct SyntaxTree {
    grammar_id: GrammarId,
    grammar: &'static CompiledGrammar,
    parser: Parser,
    tree: Option<Tree>,
    last_parse: Option<Duration>,
    stale: bool,
    /// Highlights of embedded snippets (Markdown fences, inline runs and
    /// front matter), keyed by grammar and text hash.
    injections: Mutex<InjectionCache>,
}

impl std::fmt::Debug for SyntaxTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxTree")
            .field("grammar", &self.grammar_id)
            .field("has_tree", &self.tree.is_some())
            .field("last_parse", &self.last_parse)
            .finish()
    }
}

/// Most lines read on each side to find where a block ends.
const MAX_BLOCK_LINES: usize = 5_000;

/// A block of code and the guide that stands for it
/// ([`SyntaxTree::block_around`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The display column of the line that opens the block.
    pub column: u32,
    /// The lines inside it, without the line that opens it and, where it
    /// stands at the same depth, the one that closes it.
    pub lines: Range<usize>,
}

/// Whether the part of `node` at byte `at` is what closes it: a bracket, a
/// word such as `end`, or an end tag.
fn closes(node: &tree_sitter::Node, at: usize) -> bool {
    node.child(node.child_count().saturating_sub(1))
        .into_iter()
        .chain(node.first_child_for_byte(at))
        .any(|c| {
            c.start_byte() == at
                && (!c.is_named() || c.kind().contains("end_tag") || c.kind().contains("closing"))
        })
}

/// The last line a node covers (a node that ends at the start of a line
/// ends on the line before).
fn last_line_of(node: &tree_sitter::Node) -> usize {
    let end = node.end_position();
    if end.column == 0 && end.row > node.start_position().row {
        end.row - 1
    } else {
        end.row
    }
}

fn point(position: ByteTextPosition) -> Point {
    Point {
        row: position.line,
        column: position.byte_column,
    }
}

impl SyntaxTree {
    pub fn new(grammar_id: GrammarId) -> Result<Self, SyntaxError> {
        let grammar = compiled(grammar_id)?;
        let mut parser = Parser::new();
        parser
            .set_language(&grammar.language)
            .map_err(|err| SyntaxError::Incompatible {
                grammar: grammar_id.name(),
                message: err.to_string(),
            })?;
        Ok(Self {
            grammar_id,
            grammar,
            parser,
            tree: None,
            last_parse: None,
            stale: false,
            injections: Mutex::default(),
        })
    }

    pub fn grammar(&self) -> GrammarId {
        self.grammar_id
    }

    /// Duration of the most recent parse, for instrumentation.
    pub fn last_parse_duration(&self) -> Option<Duration> {
        self.last_parse
    }

    /// True if the tree does not reflect the latest edits because the last
    /// parse ran out of budget. Highlights still come from the previous tree
    /// (shifted by the edits) until [`SyntaxTree::parse`] completes.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    /// The tree of exactly the text that was parsed last; `None` when edits
    /// came since that no parse has taken in. The copy shares its nodes.
    pub(crate) fn current(&self) -> Option<Tree> {
        self.tree.clone().filter(|_| !self.stale)
    }

    /// Inform the tree of an edit. Must be called for every change, in
    /// order, before the next [`SyntaxTree::parse`].
    pub fn edit(&mut self, change: &AppliedChange) {
        self.apply_edit(&SyntaxEdit::from(change));
    }

    /// [`SyntaxTree::edit`] for an edit description without text.
    pub fn apply_edit(&mut self, edit: &SyntaxEdit) {
        if let Some(tree) = &mut self.tree {
            tree.edit(&InputEdit {
                start_byte: edit.start_byte,
                old_end_byte: edit.old_end_byte,
                new_end_byte: edit.new_end_byte,
                start_position: point(edit.start_position),
                old_end_position: point(edit.old_end_position),
                new_end_position: point(edit.new_end_position),
            });
        }
    }

    /// Parse (incrementally if a previous tree exists) with [`PARSE_BUDGET`].
    pub fn parse(&mut self, rope: &Rope) -> bool {
        self.parse_within(rope, PARSE_BUDGET)
    }

    /// Parse with a time budget. Returns `true` if the tree is up to date.
    /// When the budget runs out, the previous (edited) tree is kept so
    /// highlighting stays usable, and the tree is marked stale; call again
    /// later (for example when the UI is idle) to finish.
    pub fn parse_within(&mut self, rope: &Rope, budget: Duration) -> bool {
        let started = Instant::now();
        self.parse_until(rope, &|| started.elapsed() > budget)
    }

    /// Forget the tree so the next parse starts from scratch (used when
    /// edits were missed and the old tree can no longer be trusted).
    pub fn reset(&mut self) {
        self.tree = None;
        self.stale = false;
        self.parser.reset();
    }

    /// Parse until done or until `stop` returns `true` (checked
    /// periodically by Tree-sitter). Returns `true` if the tree is up to
    /// date; on stop the edited old tree is kept and marked stale.
    pub fn parse_until(&mut self, rope: &Rope, stop: &dyn Fn() -> bool) -> bool {
        if rope.len_bytes() > MAX_SYNTAX_BYTES {
            self.tree = None;
            self.stale = false;
            return true;
        }
        let started = Instant::now();
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= rope.len_bytes() {
                return &[];
            }
            let (chunk, chunk_start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - chunk_start..]
        };
        let mut over_budget = |_: &tree_sitter::ParseState| {
            if stop() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let options = ParseOptions::new().progress_callback(&mut over_budget);
        let tree = self
            .parser
            .parse_with_options(&mut read, self.tree.as_ref(), Some(options));
        self.last_parse = Some(started.elapsed());
        match tree {
            Some(tree) => {
                self.tree = Some(tree);
                self.stale = false;
                true
            }
            None => {
                // The text may change before the next attempt, so never resume
                // a cancelled parse; start again from the edited old tree.
                self.parser.reset();
                self.stale = true;
                false
            }
        }
    }

    /// The byte ranges of the syntax nodes that contain `range` and are
    /// larger than it, innermost first, at most `max` (P4-023 structural
    /// selection). Empty without a tree.
    pub fn enclosing_ranges(&self, range: Range<usize>, max: usize) -> Vec<Range<usize>> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let Some(mut node) = tree
            .root_node()
            .descendant_for_byte_range(range.start, range.end)
        else {
            return Vec::new();
        };
        let mut out: Vec<Range<usize>> = Vec::new();
        loop {
            let r = node.byte_range();
            if r.start <= range.start && r.end >= range.end && r != range && out.last() != Some(&r)
            {
                out.push(r);
                if out.len() >= max {
                    break;
                }
            }
            match node.parent() {
                Some(parent) => node = parent,
                None => break,
            }
        }
        out
    }

    /// The block around `line` (from 0), for the guide that is drawn for it
    /// (P4E-033). On the first line of a block and on the line that closes
    /// one it is that block, elsewhere the innermost one around the line.
    /// Parts at the same depth, as of `if` and `else`, are blocks of their
    /// own. `None` without a tree and where the tree knows none.
    pub fn block_around(&self, rope: &Rope, line: usize, tab_size: u32) -> Option<Block> {
        let root = self.tree.as_ref()?.root_node();
        if line >= rope.len_lines() {
            return None;
        }
        let indent = |line: usize| {
            let text = rope.get_line(line)?;
            ide_text::indentation(text.chars(), tab_size)
        };
        // The smallest node at a character, and those around it up to the
        // whole file, which is not a block.
        let around = |byte: usize| {
            let node = root.descendant_for_byte_range(byte, byte + 1);
            std::iter::successors(node, tree_sitter::Node::parent)
                .filter(|n| n.parent().is_some())
                .take(crate::syntax_service::MAX_ENCLOSING)
        };
        // Where a line's text starts and the node there, for a line of code:
        // not a blank one, a comment, a directive or the middle of a text.
        let code = |line: usize| {
            let (column, chars) = indent(line)?;
            let start = rope.line_to_byte(line) + chars;
            let node = root.descendant_for_byte_range(start, start + 1)?;
            // The text between two tags begins before its first line.
            let skipped = node.start_position().row < line && node.kind() != "jsx_text"
                || node.parent().is_some_and(|text| {
                    // The quotes that close a text, or an escape in it.
                    text.kind().contains("string") && text.start_position().row < line
                })
                || std::iter::successors(Some(node), tree_sitter::Node::parent)
                    .take_while(|n| n.start_byte() == start)
                    .any(|n| {
                        let kind = n.kind();
                        kind.contains("comment")
                            || kind.starts_with(['#'])
                            || kind.starts_with("preproc")
                    });
            (!skipped).then_some(column)
        };
        // Whether the code after a block's first line is deeper than it.
        let opens = |first: usize, last: usize, column: u32| {
            (first + 1..=last.min(first + MAX_BLOCK_LINES))
                .find_map(code)
                .is_some_and(|c| c > column)
        };
        let block = |first: usize, last: usize, column: u32| {
            let at = line.clamp(first + 1, last);
            // Cut at the nearest code at the block's own depth.
            let above = (first + 1..at)
                .rev()
                .take(MAX_BLOCK_LINES)
                .find(|l| code(*l) == Some(column));
            let below = (at..=last)
                .take(MAX_BLOCK_LINES)
                .find(|l| code(*l) == Some(column));
            Block {
                column,
                lines: above.map_or(first + 1, |l| l + 1)..below.unwrap_or(last + 1),
            }
        };
        let own = indent(line);
        let start = rope.line_to_byte(line) + own.map_or(0, |(_, chars)| chars);
        if let Some(column) = code(line) {
            let text = rope.line(line);
            let blanks = text
                .bytes_at(text.len_bytes())
                .reversed()
                .take_while(u8::is_ascii_whitespace)
                .count();
            let end = rope.line_to_byte(line) + text.len_bytes() - blanks;
            let opened = around(end.saturating_sub(1))
                .chain(around(start))
                .filter(|n| n.start_position().row == line)
                .map(|n| last_line_of(&n))
                .find(|last| *last > line && opens(line, *last, column));
            if let Some(last) = opened {
                return Some(block(line, last, column));
            }
        }
        // A comment, a directive and text in quotes may stand anywhere:
        // like a blank line, they are where the code around them is.
        let own = code(line);
        for node in around(start) {
            let (first, last) = (node.start_position().row, last_line_of(&node));
            if first >= line || last < line {
                continue;
            }
            let Some(column) = code(first) else {
                continue;
            };
            let inside = match own {
                Some(own) => {
                    own > column || (own == column && last == line && closes(&node, start))
                }
                // A list of statements is no block of its first one.
                None => !node.child(0).is_some_and(|c| {
                    c.start_byte() == node.start_byte()
                        && last_line_of(&c) > first
                        && last_line_of(&c) < line
                }),
            };
            if inside && opens(first, last, column) {
                return Some(block(first, last, column));
            }
        }
        None
    }

    /// Folds the syntax tree knows that indentation does not (P4-023):
    /// runs of comments, runs of imports, and `region` / `endregion`
    /// marker pairs, each spanning at least two lines, in document order.
    /// At most [`MAX_SYNTAX_FOLDS`]; a tree with more than
    /// [`MAX_FOLD_VISITS`] nodes is read only that far. Empty without a
    /// tree.
    pub fn folds(&self, rope: &Rope) -> SyntaxFolds {
        let mut out = SyntaxFolds::default();
        let Some(tree) = &self.tree else {
            return out;
        };
        let mut markers: Vec<(usize, bool)> = Vec::new();
        let mut stack = vec![tree.root_node()];
        let mut visits = 0usize;
        'walk: while let Some(node) = stack.pop() {
            let mut cursor = node.walk();
            // A run of siblings of one kind: its first and last line.
            let mut comments: Option<(usize, usize)> = None;
            let mut imports: Option<(usize, usize)> = None;
            let mut children = Vec::new();
            for child in node.children(&mut cursor) {
                visits += 1;
                if visits > MAX_FOLD_VISITS {
                    out.truncated = true;
                    break 'walk;
                }
                let kind = child.kind();
                let (first, last) = (child.start_position().row, last_line_of(&child));
                let is_comment = kind.contains("comment");
                let marker = if is_comment || kind.starts_with("preproc") {
                    region_marker(rope, child.byte_range())
                } else {
                    None
                };
                if let Some(start) = marker {
                    markers.push((first, start));
                    close_run(&mut comments, FoldKind::Comment, &mut out);
                    continue;
                }
                if is_comment {
                    match &mut comments {
                        Some((_, end)) if first <= *end + 1 => *end = (*end).max(last),
                        _ => {
                            close_run(&mut comments, FoldKind::Comment, &mut out);
                            comments = Some((first, last));
                        }
                    }
                    continue;
                }
                if IMPORT_KINDS.contains(&kind) {
                    match &mut imports {
                        // Blank lines and comments between imports keep
                        // the run; those comments are part of it.
                        Some((_, end)) => {
                            comments = None;
                            *end = (*end).max(last);
                        }
                        None => {
                            close_run(&mut comments, FoldKind::Comment, &mut out);
                            imports = Some((first, last));
                        }
                    }
                    continue;
                }
                close_run(&mut imports, FoldKind::Imports, &mut out);
                close_run(&mut comments, FoldKind::Comment, &mut out);
                if child.child_count() > 0 {
                    children.push(child);
                }
            }
            close_run(&mut comments, FoldKind::Comment, &mut out);
            close_run(&mut imports, FoldKind::Imports, &mut out);
            stack.extend(children.into_iter().rev());
        }
        // Regions: each end closes the nearest open start.
        markers.sort_by_key(|(line, _)| *line);
        let mut open = Vec::new();
        for (line, start) in markers {
            if start {
                open.push(line);
            } else if let Some(first) = open.pop()
                && line > first
            {
                out.folds.push(SyntaxFold {
                    start_line: first,
                    end_line: line,
                    kind: FoldKind::Region,
                });
            }
        }
        out.folds
            .sort_by_key(|f| (f.start_line, std::cmp::Reverse(f.end_line)));
        if out.folds.len() > MAX_SYNTAX_FOLDS {
            out.folds.truncate(MAX_SYNTAX_FOLDS);
            out.truncated = true;
        }
        out
    }

    /// Classified, non-overlapping spans intersecting `byte_range`.
    pub fn highlights(&self, rope: &Rope, byte_range: Range<usize>) -> Vec<HighlightSpan> {
        self.highlights_with_regions(rope, byte_range, &[], &[])
    }

    /// [`Self::highlights`], with annotated embedded regions (ADR 0096)
    /// highlighted in their own language where it has a built-in grammar
    /// or is one of `lexical`, coloured by a lexer (Markdown's fences too).
    /// Region spans map to the host through each region's source map;
    /// spans that overlap an interpolation placeholder are left out, so
    /// host code inside a literal keeps the literal's colour. Bounded like
    /// Markdown's injections and cached by content.
    pub fn highlights_with_regions(
        &self,
        rope: &Rope,
        byte_range: Range<usize>,
        regions: &[EmbeddedRegion],
        lexical: &[LexicalLanguage],
    ) -> Vec<HighlightSpan> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let end = byte_range.end.min(rope.len_bytes());
        let start = byte_range.start.min(end);
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(start..end);
        let text = |node: Node| {
            let range = node.byte_range();
            let range = range.start.min(rope.len_bytes())..range.end.min(rope.len_bytes());
            rope.byte_slice(range).chunks().map(str::as_bytes)
        };
        let mut raw = Vec::new();
        let mut captures = cursor.captures(&self.grammar.query, tree.root_node(), text);
        while let Some((query_match, capture_index)) = captures.next() {
            let capture = query_match.captures()[*capture_index];
            if let Some(class) = self.grammar.classes[capture.index as usize] {
                let range = capture.node.byte_range();
                raw.push(HighlightSpan {
                    bytes: range.start.max(start)..range.end.min(end),
                    class,
                });
            }
        }
        if self.grammar_id == GrammarId::Markdown {
            self.markdown_injections(tree, rope, start..end, lexical, &mut raw);
        }
        let visible: Vec<&EmbeddedRegion> = regions
            .iter()
            .filter(|r| r.host.start < end && start < r.host.end)
            .take(MAX_INJECTIONS)
            .collect();
        for region in visible {
            self.region_spans(region, start..end, lexical, &mut raw);
        }
        flatten(raw)
    }

    /// Spans of one region in its own language, mapped to the host and
    /// clipped to `visible`. Nothing for a language without a grammar
    /// or a lexer, a region over the snippet bound, or a span over a placeholder.
    fn region_spans(
        &self,
        region: &EmbeddedRegion,
        visible: Range<usize>,
        lexical: &[LexicalLanguage],
        raw: &mut Vec<HighlightSpan>,
    ) {
        // Language ids and fence tags share their spellings (`csharp`).
        let language = region.target.language.as_str();
        let injected = match grammar_for_fence(language) {
            Some(grammar) => Injected::Grammar(grammar),
            None => match lexical_for_fence(lexical, language) {
                Some(found) => Injected::Lexical {
                    dialect: found.dialect(region.target.dialect.as_deref()),
                    language: found,
                },
                None => return,
            },
        };
        if region.text.len() > MAX_INJECTION_BYTES {
            return;
        }
        let placeholders: Vec<Range<usize>> = region
            .map
            .segments()
            .iter()
            .filter(|s| s.kind == SegmentKind::Placeholder)
            .map(|s| s.virt.clone())
            .collect();
        for span in self.injected_spans(injected, &region.text).iter() {
            if placeholders
                .iter()
                .any(|p| span.bytes.start < p.end && p.start < span.bytes.end)
            {
                continue;
            }
            let Some(bytes) = region.map.range_to_host_display(span.bytes.clone()) else {
                continue;
            };
            let bytes = bytes.start.max(visible.start)..bytes.end.min(visible.end);
            if bytes.start < bytes.end {
                raw.push(HighlightSpan {
                    bytes,
                    class: span.class,
                });
            }
        }
    }

    /// What Markdown embeds that intersects `visible`, in document order
    /// and bounded like highlighting: embedded regions (ADR 0096) and the
    /// runs of Markdown's own inline grammar.
    /// Fences naming a language of `lexical` count too.
    fn markdown_pieces(
        &self,
        tree: &Tree,
        rope: &Rope,
        visible: Range<usize>,
        lexical: &[LexicalLanguage],
    ) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if node.end_byte() <= visible.start || node.start_byte() >= visible.end {
                continue;
            }
            if pieces.len() >= MAX_INJECTIONS {
                break;
            }
            let found = match node.kind() {
                // The fence's info string names the language: an annotation.
                "fenced_code_block" => fence_injection(node, rope, lexical)
                    .map(|(language, range)| (Some((language, RegionSource::Annotation)), range)),
                // Front matter: the core's own syntactic rule.
                "minus_metadata" => inner_lines(node.byte_range(), rope).map(|range| {
                    (
                        Some((GrammarId::Yaml.name(), RegionSource::Syntactic)),
                        range,
                    )
                }),
                "plus_metadata" => inner_lines(node.byte_range(), rope).map(|range| {
                    (
                        Some((GrammarId::Toml.name(), RegionSource::Syntactic)),
                        range,
                    )
                }),
                "inline" => Some((None, node.byte_range())),
                _ => {
                    let mut cursor = node.walk();
                    stack.extend(node.children(&mut cursor));
                    continue;
                }
            };
            let Some((what, range)) = found else {
                continue;
            };
            if range.is_empty() || range.len() > MAX_INJECTION_BYTES {
                continue;
            }
            pieces.push(match what {
                None => Piece::Inline(range),
                Some((language, source)) => Piece::Region(EmbeddedRegion {
                    text: rope.byte_slice(range.clone()).chunks().collect(),
                    map: SourceMap::identity(range.clone()),
                    literal: range.clone(),
                    host: range,
                    target: Target {
                        language: crate::LanguageId::new(language),
                        dialect: None,
                    },
                    provenance: Provenance {
                        source,
                        contributor: MARKDOWN_CONTRIBUTOR.into(),
                        activation: 0,
                        host_revision: 0,
                    },
                    depth: 0,
                }),
            });
        }
        pieces
    }

    /// Markdown's embedded regions intersecting `visible` (ADR 0096):
    /// fenced code whose info string names a known language (an
    /// annotation) and YAML or TOML front matter (a built-in syntactic
    /// rule). The text of a region is the host text unchanged. Empty for
    /// other grammars or before the first parse.
    pub fn embedded_regions(
        &self,
        rope: &Rope,
        visible: Range<usize>,
        host_revision: u64,
    ) -> Vec<EmbeddedRegion> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        if self.grammar_id != GrammarId::Markdown {
            return Vec::new();
        }
        let regions = self
            .markdown_pieces(tree, rope, visible, &[])
            .into_iter()
            .filter_map(|p| match p {
                Piece::Region(mut r) => {
                    r.provenance.host_revision = host_revision;
                    Some(r)
                }
                Piece::Inline(_) => None,
            })
            .collect();
        embedded::select(regions, &HIGHLIGHT_REGION_LIMITS).0
    }

    /// Regions named by explicit annotations (ADR 0096): a comment holding
    /// `language=<id>` (and optionally `dialect=<d>`) on the line before a
    /// string literal, or before it on the same line. The literal is
    /// decoded by `codec`; one it cannot decode is not a region, and
    /// `language=none` leaves its literal alone. Bounded by `limits`.
    pub fn annotated_regions(
        &self,
        rope: &Rope,
        codec: &dyn LiteralCodec,
        provenance: &Provenance,
        limits: &EmbeddedLimits,
    ) -> (Vec<EmbeddedRegion>, embedded::Dropped) {
        let Some(tree) = &self.tree else {
            return Default::default();
        };
        let kinds = codec.literal_kinds();
        let host: String = rope.chunks().collect();
        let root = tree.root_node();
        // Annotations are rare: find their text first and look at the tree
        // only around each one, so a file without any costs one scan of
        // its text.
        let mut comments: Vec<(usize, Range<usize>, Option<Target>)> = Vec::new();
        let mut from = 0;
        let mut candidates = 0usize;
        while let Some(found) = host[from..].find(ANNOTATION) {
            let at = from + found;
            from = at + ANNOTATION.len();
            candidates += 1;
            if candidates > MAX_ANNOTATION_CANDIDATES {
                break;
            }
            let Some(mut node) = root.descendant_for_byte_range(at, from) else {
                continue;
            };
            while !node.kind().contains("comment") {
                match node.parent() {
                    Some(parent) => node = parent,
                    None => break,
                }
            }
            let range = node.byte_range();
            if !node.kind().contains("comment")
                || range.len() > 512
                || comments.last().is_some_and(|(_, r, _)| *r == range)
            {
                continue;
            }
            if let Some(target) = embedded::parse_annotation(&host[range.clone()]) {
                comments.push((node.end_position().row, range, target));
            }
        }
        if comments.is_empty() {
            return Default::default();
        }
        let mut regions = Vec::new();
        let mut dropped = embedded::Dropped::default();
        let mut visited = 0usize;
        let total = comments.len();
        // `language=none` annotations among the rest: never regions.
        let none_total = comments.iter().filter(|(_, _, t)| t.is_none()).count();
        let mut skipped_none = 0usize;
        for (n, (row, comment, target)) in comments.into_iter().enumerate() {
            // Regions are kept in document order, so once the count is
            // reached the rest are counted, not decoded.
            if regions.len() == limits.max_regions {
                dropped.over_limit += (total - n) - (none_total - skipped_none);
                break;
            }
            if target.is_none() {
                skipped_none += 1;
            }
            // The literal starts after the comment, on its line or the next.
            let end = comment.end;
            let limit = host[end..]
                .match_indices('\n')
                .nth(1)
                .map_or(host.len(), |(i, _)| end + i);
            let Some(literal) = first_node_of(root, kinds, end..limit, &mut visited) else {
                continue;
            };
            if visited > MAX_ANNOTATION_NODES {
                break;
            }
            let literal_row = literal.start_position().row;
            if literal_row != row && literal_row != row + 1 {
                continue;
            }
            let literal = literal.byte_range();
            let Some(target) = target else {
                continue;
            };
            // Two annotations naming one literal: the first wins.
            if regions
                .last()
                .is_some_and(|r: &EmbeddedRegion| r.literal == literal)
            {
                dropped.overlapping += 1;
                continue;
            }
            if literal.len() > limits.max_region_bytes {
                dropped.over_limit += 1;
                continue;
            }
            let Ok(decoded) = codec.decode(&host, literal.clone(), &embedded::default_placeholder)
            else {
                continue;
            };
            regions.push(EmbeddedRegion {
                host: decoded.map.host(),
                literal: literal.clone(),
                target,
                text: decoded.text,
                map: decoded.map,
                provenance: Provenance {
                    source: RegionSource::Annotation,
                    ..provenance.clone()
                },
                depth: 0,
            });
        }
        let (kept, more) = embedded::select(regions, limits);
        dropped.overlapping += more.overlapping;
        dropped.over_limit += more.over_limit;
        (kept, dropped)
    }

    /// The literal that holds `at`: the outermost node of one of `kinds`
    /// around it (pieces that belong together are one literal).
    pub fn literal_at(&self, kinds: &[&str], at: usize) -> Option<Range<usize>> {
        let root = self.tree.as_ref()?.root_node();
        // At an end, the node before the place as well as the one after.
        [at..at, at.saturating_sub(1)..at]
            .into_iter()
            .find_map(|r| {
                let mut node = root.descendant_for_byte_range(r.start, r.end);
                let mut found = None;
                while let Some(n) = node {
                    if kinds.contains(&n.kind()) {
                        found = Some(n.byte_range());
                    }
                    node = n.parent();
                }
                found
            })
    }

    /// Highlight what Markdown embeds, for the visible range only: regions
    /// in their own language through their source maps, and inline runs
    /// (emphasis, code spans, links). Each snippet is parsed on its own,
    /// bounded by [`MAX_INJECTION_BYTES`], and cached by content.
    fn markdown_injections(
        &self,
        tree: &Tree,
        rope: &Rope,
        visible: Range<usize>,
        lexical: &[LexicalLanguage],
        raw: &mut Vec<HighlightSpan>,
    ) {
        let push = |raw: &mut Vec<HighlightSpan>, bytes: Range<usize>, class| {
            let bytes = bytes.start.max(visible.start)..bytes.end.min(visible.end);
            if bytes.start < bytes.end {
                raw.push(HighlightSpan { bytes, class });
            }
        };
        let mut regions = Vec::new();
        for piece in self.markdown_pieces(tree, rope, visible.clone(), lexical) {
            match piece {
                Piece::Inline(range) => {
                    let text: String = rope.byte_slice(range.clone()).chunks().collect();
                    for span in self.injected_spans(Injected::Inline, &text).iter() {
                        let bytes = span.bytes.start + range.start..span.bytes.end + range.start;
                        push(raw, bytes, span.class);
                    }
                }
                Piece::Region(region) => regions.push(region),
            }
        }
        let (regions, _) = embedded::select(regions, &HIGHLIGHT_REGION_LIMITS);
        for region in regions {
            self.region_spans(&region, visible.clone(), lexical, raw);
        }
    }

    fn injected_spans(&self, what: Injected<'_>, text: &str) -> Arc<Vec<HighlightSpan>> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        what.hash(&mut hasher);
        text.hash(&mut hasher);
        let key = hasher.finish();
        let mut cache = self.injections.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = cache.get(key) {
            return found;
        }
        let parsed = |grammar: Option<&CompiledGrammar>| {
            grammar.map_or_else(Vec::new, |g| snippet_spans(g, text))
        };
        let spans = Arc::new(match what {
            Injected::Grammar(id) => parsed(compiled(id).ok()),
            Injected::Inline => parsed(inline_grammar()),
            Injected::Lexical { language, dialect } => language.spans(text, dialect),
        });
        cache.put(key, Arc::clone(&spans));
        spans
    }
}

/// Largest embedded snippet highlighted on its own (bytes).
pub const MAX_INJECTION_BYTES: usize = 64 * 1024;
/// Most snippets highlighted for one visible range.
const MAX_INJECTIONS: usize = 512;
/// Syntax nodes visited when looking for annotated literals in one
/// document.
const MAX_ANNOTATION_NODES: usize = 1_000_000;
/// The text every annotation holds.
const ANNOTATION: &str = "language=";
/// Occurrences of [`ANNOTATION`] looked at in one document.
const MAX_ANNOTATION_CANDIDATES: usize = 4096;

/// The first node of one of `kinds` starting inside `within`, not
/// descending into such nodes. Only children overlapping `within` are
/// visited (found by byte, not by walking every sibling); `visited`
/// counts them against [`MAX_ANNOTATION_NODES`].
fn first_node_of<'t>(
    root: Node<'t>,
    kinds: &[&str],
    within: Range<usize>,
    visited: &mut usize,
) -> Option<Node<'t>> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        *visited += 1;
        if *visited > MAX_ANNOTATION_NODES {
            return None;
        }
        if kinds.contains(&node.kind()) {
            if node.start_byte() >= within.start && node.start_byte() < within.end {
                return Some(node);
            }
            continue;
        }
        // Children overlapping `within`, pushed last first so the
        // earliest is looked at first.
        let mut children = Vec::new();
        let mut child = node.first_child_for_byte(within.start);
        while let Some(c) = child {
            if c.start_byte() >= within.end {
                break;
            }
            *visited += 1;
            if c.end_byte() > within.start {
                children.push(c);
            }
            child = c.next_sibling();
        }
        stack.extend(children.into_iter().rev());
    }
    None
}
/// The contributor named in the provenance of Markdown's regions.
pub const MARKDOWN_CONTRIBUTOR: &str = "builtin:markdown";
/// Region bounds for one visible range (the snippet bounds above).
const HIGHLIGHT_REGION_LIMITS: EmbeddedLimits = EmbeddedLimits {
    max_regions: MAX_INJECTIONS,
    max_region_bytes: MAX_INJECTION_BYTES,
    max_decoded_bytes: MAX_INJECTIONS * MAX_INJECTION_BYTES,
    max_depth: 0,
};

/// One thing Markdown embeds.
enum Piece {
    Region(EmbeddedRegion),
    /// A run of Markdown's inline grammar.
    Inline(Range<usize>),
}
/// Snippet highlights kept per document.
const INJECTION_CACHE: usize = 256;

#[derive(Debug, Clone, Copy)]
enum Injected<'a> {
    Grammar(GrammarId),
    Inline,
    /// A language coloured by a lexer, read as `dialect`.
    Lexical {
        language: &'a LexicalLanguage,
        dialect: Option<&'a str>,
    },
}

impl std::hash::Hash for Injected<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Injected::Grammar(id) => id.hash(state),
            Injected::Inline => {}
            Injected::Lexical { language, dialect } => {
                language.highlighter.id().hash(state);
                dialect.hash(state);
                for (key, value) in &language.settings {
                    key.hash(state);
                    value.hash(state);
                }
            }
        }
    }
}

/// The lexer-coloured language a region or fence names.
fn lexical_for_fence<'a>(lexical: &'a [LexicalLanguage], tag: &str) -> Option<&'a LexicalLanguage> {
    lexical
        .iter()
        .find(|l| l.language.as_str().eq_ignore_ascii_case(tag))
}

#[derive(Debug, Default)]
struct InjectionCache {
    entries: std::collections::HashMap<u64, (u64, Arc<Vec<HighlightSpan>>)>,
    tick: u64,
}

impl InjectionCache {
    fn get(&mut self, key: u64) -> Option<Arc<Vec<HighlightSpan>>> {
        self.tick += 1;
        let tick = self.tick;
        self.entries.get_mut(&key).map(|(used, spans)| {
            *used = tick;
            Arc::clone(spans)
        })
    }

    fn put(&mut self, key: u64, spans: Arc<Vec<HighlightSpan>>) {
        if self.entries.len() >= INJECTION_CACHE {
            // Drop the least recently used half.
            let mut ticks: Vec<u64> = self.entries.values().map(|(t, _)| *t).collect();
            ticks.sort_unstable();
            let cut = ticks[ticks.len() / 2];
            self.entries.retain(|_, (t, _)| *t > cut);
        }
        self.entries.insert(key, (self.tick, spans));
    }
}

/// The language and content range of a fenced code block, when the fence
/// names a known language other than Markdown.
fn fence_injection<'a>(
    node: Node,
    rope: &Rope,
    lexical: &'a [LexicalLanguage],
) -> Option<(&'a str, Range<usize>)> {
    let mut cursor = node.walk();
    let mut language = None;
    let mut content = None;
    for child in node.children(&mut cursor) {
        match child.kind() {
            "info_string" => {
                let mut inner = child.walk();
                for part in child.children(&mut inner) {
                    if part.kind() == "language" {
                        let tag: String = rope.byte_slice(part.byte_range()).chunks().collect();
                        language = match grammar_for_fence(&tag) {
                            Some(GrammarId::Markdown) => None,
                            Some(grammar) => Some(grammar.name()),
                            None => lexical_for_fence(lexical, &tag).map(|l| l.language.as_str()),
                        };
                    }
                }
            }
            "code_fence_content" => content = Some(child.byte_range()),
            _ => {}
        }
    }
    Some((language?, content?))
}

/// The lines between a front-matter block's first and last line.
fn inner_lines(range: Range<usize>, rope: &Rope) -> Option<Range<usize>> {
    let text: String = rope.byte_slice(range.clone()).chunks().collect();
    let first = text.find('\n')? + 1;
    let body = text[first..].trim_end_matches(['\n', '\r']);
    let last = body.rfind('\n').map_or(0, |i| i + 1);
    Some(range.start + first..range.start + first + last)
}

static INLINE: OnceLock<Result<CompiledGrammar, String>> = OnceLock::new();

/// Markdown's inline grammar (emphasis, code spans, links), which
/// Tree-sitter keeps separate from the block grammar.
fn inline_grammar() -> Option<&'static CompiledGrammar> {
    INLINE
        .get_or_init(|| {
            compile(
                tree_sitter_md::INLINE_LANGUAGE.into(),
                tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
            )
        })
        .as_ref()
        .ok()
}

/// Highlight a whole snippet with a one-off parse.
fn snippet_spans(grammar: &CompiledGrammar, text: &str) -> Vec<HighlightSpan> {
    let mut parser = Parser::new();
    if parser.set_language(&grammar.language).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let mut cursor = QueryCursor::new();
    let mut raw = Vec::new();
    let mut captures = cursor.captures(&grammar.query, tree.root_node(), text.as_bytes());
    while let Some((query_match, capture_index)) = captures.next() {
        let capture = query_match.captures()[*capture_index];
        if let Some(class) = grammar.classes[capture.index as usize] {
            raw.push(HighlightSpan {
                bytes: capture.node.byte_range(),
                class,
            });
        }
    }
    flatten(raw)
}

/// Resolve nested and duplicate captures into non-overlapping spans: inner
/// nodes override their parents; for identical ranges the first pattern
/// (highest precedence) wins.
fn flatten(mut spans: Vec<HighlightSpan>) -> Vec<HighlightSpan> {
    spans.retain(|s| s.bytes.start < s.bytes.end);
    // Stable: equal ranges keep query pattern order.
    spans.sort_by(|a, b| {
        a.bytes
            .start
            .cmp(&b.bytes.start)
            .then(b.bytes.end.cmp(&a.bytes.end))
    });
    let mut out: Vec<HighlightSpan> = Vec::with_capacity(spans.len());
    let mut stack: Vec<HighlightSpan> = Vec::new();
    let mut pos = 0usize;

    let emit = |out: &mut Vec<HighlightSpan>, range: Range<usize>, class: HighlightClass| {
        if range.start >= range.end {
            return;
        }
        if let Some(last) = out.last_mut()
            && last.class == class
            && last.bytes.end == range.start
        {
            last.bytes.end = range.end;
            return;
        }
        out.push(HighlightSpan {
            bytes: range,
            class,
        });
    };

    for mut span in spans {
        while let Some(top) = stack.last() {
            if top.bytes.end > span.bytes.start {
                break;
            }
            let top = stack.pop().expect("non-empty");
            emit(&mut out, pos.max(top.bytes.start)..top.bytes.end, top.class);
            pos = pos.max(top.bytes.end);
        }
        if let Some(top) = stack.last() {
            if top.bytes == span.bytes {
                continue; // first pattern wins
            }
            span.bytes.end = span.bytes.end.min(top.bytes.end);
            emit(
                &mut out,
                pos.max(top.bytes.start)..span.bytes.start,
                top.class,
            );
        }
        pos = pos.max(span.bytes.start);
        stack.push(span);
    }
    while let Some(top) = stack.pop() {
        emit(&mut out, pos.max(top.bytes.start)..top.bytes.end, top.class);
        pos = pos.max(top.bytes.end);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_text::{Document, EditCommand, Selection};

    #[test]
    fn remembered_regions_are_bounded_and_those_in_use_stay() {
        let mut cache = InjectionCache::default();
        let spans = Arc::new(Vec::new());
        for key in 0..INJECTION_CACHE as u64 * 4 {
            assert!(cache.get(key).is_none());
            cache.put(key, Arc::clone(&spans));
            assert!(cache.entries.len() <= INJECTION_CACHE);
            // The first region is drawn in every picture.
            assert!(cache.get(0).is_some(), "after {key}");
        }
    }

    fn classes_for(tree: &SyntaxTree, doc: &Document, needle: &str) -> Vec<HighlightClass> {
        let text = doc.text();
        let start = text.find(needle).expect("needle present");
        tree.highlights(doc.rope(), 0..doc.len_bytes())
            .into_iter()
            .filter(|s| s.bytes.start <= start && start < s.bytes.end)
            .map(|s| s.class)
            .collect()
    }

    fn folds_of(grammar: GrammarId, text: &str) -> Vec<(usize, usize, FoldKind)> {
        let doc = Document::from_text(text);
        let mut tree = SyntaxTree::new(grammar).unwrap();
        tree.parse(doc.rope());
        let folds = tree.folds(doc.rope());
        assert!(!folds.truncated);
        folds
            .folds
            .iter()
            .map(|f| (f.start_line, f.end_line, f.kind))
            .collect()
    }

    #[test]
    fn folds_find_comment_runs_imports_and_regions() {
        use FoldKind::*;
        let rust = "\
use std::fmt;
use std::io;

use std::fs;
// region: helpers
/// One.
/// Two.
fn a() {
    // single
}
/* block
   comment */
// endregion
fn b() {}
";
        assert_eq!(
            folds_of(GrammarId::Rust, rust),
            [
                (0, 3, Imports),
                (4, 12, Region),
                (5, 6, Comment),
                (10, 11, Comment)
            ]
        );
        let python = "import os\nfrom sys import path\n# a\n# b\nx = 1\n";
        assert_eq!(
            folds_of(GrammarId::Python, python),
            [(0, 1, Imports), (2, 3, Comment)]
        );
        let csharp = "using System;\nusing System.IO;\n#region Fields\nclass A {}\n#endregion\n";
        assert_eq!(
            folds_of(GrammarId::CSharp, csharp),
            [(0, 1, Imports), (2, 4, Region)]
        );
        let cpp = "#include <a>\n#include <b>\n#pragma region X\nint a;\n#pragma endregion\n";
        let cpp_folds = folds_of(GrammarId::Cpp, cpp);
        assert!(cpp_folds.contains(&(0, 1, Imports)), "{cpp_folds:?}");
        assert!(cpp_folds.contains(&(2, 4, Region)), "{cpp_folds:?}");
        // A single-line comment or import folds nothing; an unmatched end
        // is ignored.
        assert!(folds_of(GrammarId::Rust, "use a;\n// x\n// endregion\nfn f() {}\n").is_empty());
    }

    #[test]
    fn all_builtin_grammars_compile() {
        for id in GrammarId::ALL {
            SyntaxTree::new(id).unwrap_or_else(|err| panic!("{id:?}: {err}"));
        }
    }

    #[test]
    fn highlights_rust() {
        let doc = Document::from_text("fn main() {\n    let s = \"hi\"; // note\n}\n");
        let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "fn"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(
            classes_for(&tree, &doc, "main"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "\"hi\""),
            vec![HighlightClass::String]
        );
        assert_eq!(
            classes_for(&tree, &doc, "// note"),
            vec![HighlightClass::Comment]
        );
    }

    #[test]
    fn highlights_csharp() {
        let doc = Document::from_text(
            "namespace Shop;\npublic class Cart {\n    public int Count() => 42; // n\n    string s = \"hi\";\n}\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::CSharp).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "class"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(classes_for(&tree, &doc, "Cart"), vec![HighlightClass::Type]);
        assert_eq!(
            classes_for(&tree, &doc, "Count"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "\"hi\""),
            vec![HighlightClass::String]
        );
        assert_eq!(
            classes_for(&tree, &doc, "// n"),
            vec![HighlightClass::Comment]
        );
        assert_eq!(classes_for(&tree, &doc, "42"), vec![HighlightClass::Number]);
    }

    #[test]
    fn highlights_python() {
        let doc = Document::from_text(
            "import os\n\ndef total(items):\n    \"\"\"Sum.\"\"\"\n    return len(items) + 42  # n\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::Python).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "def"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(
            classes_for(&tree, &doc, "total"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "len"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "# n"),
            vec![HighlightClass::Comment]
        );
        assert_eq!(classes_for(&tree, &doc, "42"), vec![HighlightClass::Number]);
        assert_eq!(
            classes_for(&tree, &doc, "\"\"\"Sum.\"\"\""),
            vec![HighlightClass::String]
        );
    }

    #[test]
    fn highlights_java() {
        let doc = Document::from_text(
            "package shop;\n\n@Deprecated\npublic class Main {\n    // n\n    static int total(String s) { return s.length() + 42; }\n}\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::Java).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "class"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(classes_for(&tree, &doc, "Main"), vec![HighlightClass::Type]);
        assert_eq!(
            classes_for(&tree, &doc, "total"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "String"),
            vec![HighlightClass::Type]
        );
        assert_eq!(
            classes_for(&tree, &doc, "Deprecated"),
            vec![HighlightClass::Attribute]
        );
        assert_eq!(
            classes_for(&tree, &doc, "// n"),
            vec![HighlightClass::Comment]
        );
        assert_eq!(classes_for(&tree, &doc, "42"), vec![HighlightClass::Number]);
    }

    #[test]
    fn highlights_c_and_cpp() {
        let doc = Document::from_text(
            "#include <stdio.h>\n// n\nstatic int total(int n) { return n + 42; }\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::C).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "#include"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(
            classes_for(&tree, &doc, "total"),
            vec![HighlightClass::Function]
        );
        assert_eq!(classes_for(&tree, &doc, "int"), vec![HighlightClass::Type]);
        assert_eq!(classes_for(&tree, &doc, "42"), vec![HighlightClass::Number]);
        let doc = Document::from_text(
            "namespace shop {\ntemplate <typename T> class Cart { public: T total() const; };\n}\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::Cpp).unwrap();
        tree.parse(doc.rope());
        for keyword in ["namespace", "template", "class", "public"] {
            assert_eq!(
                classes_for(&tree, &doc, keyword),
                vec![HighlightClass::Keyword],
                "{keyword}"
            );
        }
        assert_eq!(classes_for(&tree, &doc, "Cart"), vec![HighlightClass::Type]);
    }

    #[test]
    fn highlights_javascript_jsx_and_tsx() {
        let doc = Document::from_text(
            "// n\nexport function total(items) {\n  return <List items={items} />;\n}\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::JavaScript).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "function"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(
            classes_for(&tree, &doc, "total"),
            vec![HighlightClass::Function]
        );
        assert_eq!(
            classes_for(&tree, &doc, "// n"),
            vec![HighlightClass::Comment]
        );
        let doc = Document::from_text(
            "interface Props { n: number }\nexport const App = (p: Props) => <p>{p.n}</p>;\n",
        );
        let mut tree = SyntaxTree::new(GrammarId::Tsx).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "interface"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(
            classes_for(&tree, &doc, "Props"),
            vec![HighlightClass::Type]
        );
    }

    #[test]
    fn highlights_typescript() {
        let doc = Document::from_text("interface Point { x: number }\nconst p = 42;\n");
        let mut tree = SyntaxTree::new(GrammarId::TypeScript).unwrap();
        tree.parse(doc.rope());
        assert_eq!(
            classes_for(&tree, &doc, "interface"),
            vec![HighlightClass::Keyword]
        );
        assert_eq!(classes_for(&tree, &doc, "42"), vec![HighlightClass::Number]);
        assert_eq!(
            classes_for(&tree, &doc, "Point"),
            vec![HighlightClass::Type]
        );
    }

    #[test]
    fn highlights_supporting_formats() {
        let cases: [(GrammarId, &str, &str, HighlightClass); 6] = [
            (
                GrammarId::Json,
                "{\"name\": 42}",
                "42",
                HighlightClass::Number,
            ),
            (
                GrammarId::Json,
                "{\"name\": \"v\"}",
                "\"v\"",
                HighlightClass::String,
            ),
            (
                GrammarId::Yaml,
                "key: 42 # c\n",
                "# c",
                HighlightClass::Comment,
            ),
            (
                GrammarId::Toml,
                "[package]\nname = \"x\"\n",
                "\"x\"",
                HighlightClass::String,
            ),
            (
                GrammarId::Toml,
                "# c\nv = 1\n",
                "# c",
                HighlightClass::Comment,
            ),
            (
                GrammarId::Markdown,
                "# Title\n\ntext\n",
                "Title",
                HighlightClass::Keyword,
            ),
        ];
        for (grammar, source, needle, class) in cases {
            let doc = Document::from_text(source);
            let mut tree = SyntaxTree::new(grammar).unwrap();
            tree.parse(doc.rope());
            let found = classes_for(&tree, &doc, needle);
            assert!(found.contains(&class), "{grammar:?} {needle}: {found:?}");
        }
    }

    #[test]
    fn markdown_highlights_embedded_code_inline_runs_and_front_matter() {
        let source = "---\ntitle: x # note\n---\n\n# Head\n\nSee `span` and [link](a.md).\n\n```rust\nfn main() {}\n```\n\n```cobol\nMOVE A\n```\n";
        let doc = Document::from_text(source);
        let mut tree = SyntaxTree::new(GrammarId::Markdown).unwrap();
        tree.parse(doc.rope());
        assert!(classes_for(&tree, &doc, "fn").contains(&HighlightClass::Keyword));
        assert!(classes_for(&tree, &doc, "span`").contains(&HighlightClass::String));
        assert!(classes_for(&tree, &doc, "a.md").contains(&HighlightClass::Constant));
        assert!(classes_for(&tree, &doc, "# note").contains(&HighlightClass::Comment));
        assert!(!classes_for(&tree, &doc, "MOVE").contains(&HighlightClass::Keyword));
        // Only the requested range, and the same answer from the cache.
        let all = 0..doc.len_bytes();
        let first = tree.highlights(doc.rope(), all.clone());
        assert_eq!(first, tree.highlights(doc.rope(), all));
        let part = tree.highlights(doc.rope(), 0..10);
        assert!(part.iter().all(|s| s.bytes.end <= 10));
    }

    #[test]
    fn incremental_edits_match_full_parse() {
        let mut doc = Document::from_text("fn a() {}\n");
        let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
        tree.parse(doc.rope());
        let mut sel = Selection::caret(doc.len_chars());
        for text in ["// é😀 comment\n", "fn b() { let x = 1; }\n"] {
            for change in doc
                .execute(&mut sel, EditCommand::Insert(text.into()))
                .unwrap()
            {
                tree.edit(&change);
            }
            tree.parse(doc.rope());
        }
        let mut fresh = SyntaxTree::new(GrammarId::Rust).unwrap();
        fresh.parse(doc.rope());
        let all = 0..doc.len_bytes();
        assert_eq!(
            tree.highlights(doc.rope(), all.clone()),
            fresh.highlights(doc.rope(), all)
        );
    }

    #[test]
    fn spans_are_sorted_and_disjoint_and_range_limited() {
        let source = "fn main() { println!(\"{}\", 1 + 2); }\n".repeat(50);
        let doc = Document::from_text(&source);
        let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
        tree.parse(doc.rope());
        let range = 100..400;
        let spans = tree.highlights(doc.rope(), range.clone());
        assert!(!spans.is_empty());
        for pair in spans.windows(2) {
            assert!(pair[0].bytes.end <= pair[1].bytes.start);
        }
        assert!(
            spans
                .iter()
                .all(|s| s.bytes.start >= range.start && s.bytes.end <= range.end)
        );
    }

    #[test]
    fn over_budget_parse_keeps_previous_tree_until_finished() {
        let source = "fn f() { let x = 1; }\n".repeat(20_000);
        let mut doc = Document::from_text(&source);
        let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
        assert!(tree.parse(doc.rope()));
        let mut sel = Selection::caret(0);
        for change in doc
            .execute(&mut sel, EditCommand::Insert("struct S;\n".into()))
            .unwrap()
        {
            tree.edit(&change);
        }
        // A zero budget cannot finish a reparse of ~460 KB.
        assert!(!tree.parse_within(doc.rope(), Duration::ZERO));
        assert!(tree.is_stale());
        assert!(tree.has_tree(), "previous tree is kept");
        assert!(!tree.highlights(doc.rope(), 0..doc.len_bytes()).is_empty());
        assert!(tree.parse(doc.rope()));
        assert!(!tree.is_stale());
        let first = tree.highlights(doc.rope(), 0..6);
        assert_eq!(
            first[0].class,
            HighlightClass::Keyword,
            "reparse sees `struct`"
        );
    }

    /// The lines of the block around each line, and its column.
    fn blocks(grammar: GrammarId, text: &str) -> Vec<String> {
        let doc = Document::from_text(text);
        let mut tree = SyntaxTree::new(grammar).unwrap();
        assert!(tree.parse(doc.rope()));
        (0..text.lines().count())
            .map(|line| {
                tree.block_around(doc.rope(), line, 4)
                    .map_or("-".into(), |b| {
                        format!("{}:{}-{}", b.column, b.lines.start, b.lines.end - 1)
                    })
            })
            .collect()
    }

    #[test]
    fn a_line_is_in_the_block_it_opens_closes_or_stands_in() {
        let text = "\
fn a(
    x: u8,
) -> u8 {
    let t = \"
one
    two
\";

    if x > 1 {
        b();
// note

        c();
    } else {
        d();
    }
    x
}

fn e() {}
";
        assert_eq!(
            blocks(GrammarId::Rust, text),
            [
                // The parameters, from the line that opens them.
                "0:1-1", "0:1-1", // The body, over the text that stands at the margin.
                "0:3-16", "0:3-16", "0:3-16", "0:3-16", "0:3-16", "0:3-16",
                // `if` and `else` apart; a comment at the margin ends neither.
                "4:9-12", "4:9-12", "4:9-12", "4:9-12", "4:9-12", "4:14-14", "4:14-14", "4:14-14",
                "0:3-16", "0:3-16", "-", "-",
            ]
        );
    }

    #[test]
    fn a_directive_and_a_closing_tag() {
        let c = "void f(void) {\n    if (x) {\n#ifdef A\n        a();\n#endif\n    }\n}\n";
        assert_eq!(
            blocks(GrammarId::C, c),
            [
                "0:1-5", "4:2-4", "4:2-4", "4:2-4", "4:2-4", "4:2-4", "0:1-5"
            ]
        );
        let tags = "const a = <ul>\n\t<li>\n\t\tone\n\t</li>\n\t<li>two</li>\n</ul>;\n";
        assert_eq!(
            blocks(GrammarId::Tsx, tags),
            ["0:1-4", "4:2-2", "4:2-2", "4:2-2", "0:1-4", "0:1-4"]
        );
    }

    #[test]
    fn blocks_of_a_language_without_braces() {
        let text = "\
class A:
    def f(self):
        if self:
            return 1

        elif other:
            pass
        else:
            return 2

    x = 1


y = 2
";
        assert_eq!(
            blocks(GrammarId::Python, text),
            [
                "0:1-10", "4:2-8", "8:3-4", "8:3-4", "8:3-4", "8:6-6", "8:6-6", "8:8-8", "8:8-8",
                "0:1-10", "0:1-10", "-", "-", "-",
            ]
        );
    }

    #[test]
    fn flatten_resolves_nesting() {
        let spans = vec![
            HighlightSpan {
                bytes: 0..10,
                class: HighlightClass::String,
            },
            HighlightSpan {
                bytes: 2..4,
                class: HighlightClass::Escape,
            },
            HighlightSpan {
                bytes: 2..4,
                class: HighlightClass::Keyword,
            },
        ];
        assert_eq!(
            flatten(spans),
            vec![
                HighlightSpan {
                    bytes: 0..2,
                    class: HighlightClass::String
                },
                HighlightSpan {
                    bytes: 2..4,
                    class: HighlightClass::Escape
                },
                HighlightSpan {
                    bytes: 4..10,
                    class: HighlightClass::String
                },
            ]
        );
    }

    #[test]
    fn capture_names_map_to_classes() {
        assert_eq!(
            HighlightClass::from_capture_name("function.method"),
            Some(HighlightClass::Function)
        );
        assert_eq!(
            HighlightClass::from_capture_name("function.macro"),
            Some(HighlightClass::Macro)
        );
        assert_eq!(
            HighlightClass::from_capture_name("variable.builtin"),
            Some(HighlightClass::VariableBuiltin)
        );
        assert_eq!(
            HighlightClass::from_capture_name("string.special"),
            Some(HighlightClass::String)
        );
        assert_eq!(HighlightClass::from_capture_name("nonsense"), None);
    }
}

/// The grammar for a Markdown code-fence tag (`rust`, `py`, `cs`, …).
pub fn grammar_for_fence(tag: &str) -> Option<GrammarId> {
    match tag.trim().to_ascii_lowercase().as_str() {
        "rust" | "rs" => Some(GrammarId::Rust),
        "python" | "py" => Some(GrammarId::Python),
        "java" => Some(GrammarId::Java),
        "c" | "h" => Some(GrammarId::C),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => Some(GrammarId::Cpp),
        "csharp" | "cs" | "c#" | "c_sharp" => Some(GrammarId::CSharp),
        "typescript" | "ts" => Some(GrammarId::TypeScript),
        "tsx" => Some(GrammarId::Tsx),
        "javascript" | "js" | "jsx" => Some(GrammarId::JavaScript),
        "json" | "jsonc" => Some(GrammarId::Json),
        "yaml" | "yml" => Some(GrammarId::Yaml),
        "toml" => Some(GrammarId::Toml),
        "markdown" | "md" => Some(GrammarId::Markdown),
        _ => None,
    }
}

/// Highlight spans for a standalone snippet (a code block in a chat
/// answer), with a one-off parse. Empty for snippets over `max_bytes`.
pub fn highlight_snippet(grammar: GrammarId, source: &str, max_bytes: usize) -> Vec<HighlightSpan> {
    if source.len() > max_bytes {
        return Vec::new();
    }
    let Ok(mut tree) = SyntaxTree::new(grammar) else {
        return Vec::new();
    };
    let rope = Rope::from_str(source);
    if !tree.parse(&rope) {
        return Vec::new();
    }
    tree.highlights(&rope, 0..source.len())
}

/// The 1-based inclusive line range of the innermost definition (function,
/// method, class or similar) enclosing `line`, found with a one-off parse.
/// `None` for sources over `max_bytes`, unparsable sources and lines
/// outside any definition.
pub fn enclosing_definition(
    grammar: GrammarId,
    source: &str,
    line: u32,
    max_bytes: usize,
) -> Option<(u32, u32)> {
    if source.len() > max_bytes {
        return None;
    }
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&grammar.language()).ok()?;
    let tree = parser.parse(source, None)?;
    let row = usize::try_from(line.checked_sub(1)?).ok()?;
    let text = source.lines().nth(row)?;
    let column = text.len() - text.trim_start().len();
    let point = tree_sitter::Point { row, column };
    let mut node = tree.root_node().descendant_for_point_range(point, point)?;
    let kinds = grammar.definition_kinds();
    loop {
        if kinds.contains(&node.kind()) {
            let start = u32::try_from(node.start_position().row + 1).ok()?;
            let end = u32::try_from(node.end_position().row + 1).ok()?;
            return Some((start, end));
        }
        node = node.parent()?;
    }
}

#[cfg(test)]
mod definition_tests {
    use super::*;

    #[test]
    fn snippets_are_highlighted_by_fence_tag() {
        let grammar = grammar_for_fence("rs").unwrap();
        let spans = highlight_snippet(grammar, "fn main() { let x = 1; }", 1 << 16);
        assert!(spans.iter().any(|s| s.class == HighlightClass::Keyword));
        assert!(highlight_snippet(grammar, "fn a() {}", 4).is_empty());
        assert_eq!(grammar_for_fence("cobol"), None);
    }

    #[test]
    fn finds_the_enclosing_function_in_each_grammar() {
        let rust = "struct A;\n\nfn outer() {\n    let x = 1;\n    x + 1;\n}\n";
        assert_eq!(
            enclosing_definition(GrammarId::Rust, rust, 4, 1 << 20),
            Some((3, 6))
        );
        assert_eq!(
            enclosing_definition(GrammarId::Rust, rust, 2, 1 << 20),
            None
        );
        let python = "class C:\n    def m(self):\n        return 1\n";
        assert_eq!(
            enclosing_definition(GrammarId::Python, python, 3, 1 << 20),
            Some((2, 3))
        );
        let csharp = "class P {\n  int M() {\n    return 1;\n  }\n}\n";
        assert_eq!(
            enclosing_definition(GrammarId::CSharp, csharp, 3, 1 << 20),
            Some((2, 4))
        );
        assert_eq!(
            enclosing_definition(GrammarId::Rust, rust, 4, 10),
            None,
            "bounded"
        );
    }
}
