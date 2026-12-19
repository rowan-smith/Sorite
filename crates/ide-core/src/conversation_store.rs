//! The conversation store (AW-005, ADR 0081 decisions 1 to 3 and 8): many
//! conversations kept as history, with **no authority**. A conversation
//! holds turns, the model chosen for it and association metadata observed
//! when its runs started; never a charter, grant, credential or token.
//!
//! Storage is private, per user and outside every workspace:
//! `<config>/conversations/<id>/meta.json` and append-only turn chunks
//! `<id>/<n>.jsonl` (a closed chunk is never written again; the open one
//! is replaced atomically on each append, so a crash leaves the previous
//! chunk). Files are owner-only on Unix (`0700` folders, `0600` files);
//! on Windows they inherit the per-user profile folder's access list.
//! Everything read back is untrusted: bounded reads, unknown fields
//! refused, and a damaged conversation is reported and skipped without
//! affecting the others.
//!
//! The store exists only after the AI workbench is activated (AW-004) and
//! is closed (files kept) when AI is turned off. With `[ai] keep_history`
//! off it keeps conversations in memory only.
//!
//! Bounds (overload behaviour in brackets): [`MAX_CONVERSATIONS`]
//! conversations [new ones refused], [`MAX_TURNS`] turns and
//! [`MAX_CONVERSATION_BYTES`] per conversation [appends refused],
//! [`MAX_TOTAL_BYTES`] in all [appends refused], [`MAX_TURN_BYTES`] per
//! turn [truncated with a note], chunks of [`CHUNK_TURNS`] turns or
//! [`CHUNK_BYTES`] bytes, and a chunk cache of
//! [`CACHE_BYTES_PER_CONVERSATION`] per conversation and
//! [`CACHE_BYTES`] in all [least recently used chunk dropped].

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::subsystem::{Cx, Subsystem};

/// Most conversations, archived ones included.
pub const MAX_CONVERSATIONS: usize = 2_000;
/// Most turns in one conversation.
pub const MAX_TURNS: u32 = 20_000;
/// Most text bytes in one conversation.
pub const MAX_CONVERSATION_BYTES: u64 = 64 * 1024 * 1024;
/// Most text bytes across the store.
pub const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// Longest turn text kept; longer text is cut with a note.
pub const MAX_TURN_BYTES: usize = 256 * 1024;
/// Longest title (characters).
pub const MAX_TITLE: usize = 120;
/// Turns per chunk file.
pub const CHUNK_TURNS: u32 = 128;
/// Bytes of turn text per chunk file (a chunk closes when it is reached).
pub const CHUNK_BYTES: u64 = 512 * 1024;
/// Chunk cache, per conversation and in all (spec: 4 MiB and 16 MiB).
pub const CACHE_BYTES_PER_CONVERSATION: usize = 4 * 1024 * 1024;
pub const CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Most turns one paged read returns.
pub const MAX_PAGE: usize = 256;
/// Most associations a conversation keeps (the newest).
pub const MAX_ASSOCIATIONS: usize = 16;
/// Most repositories one association records.
pub const MAX_ASSOCIATED_REPOS: usize = 8;
/// Most search hits, and most bytes of turn text a text search reads.
pub const MAX_SEARCH_HITS: usize = 100;
pub const SEARCH_READ_BYTES: u64 = 32 * 1024 * 1024;
/// Archived conversations go this long after their last activity
/// (owner decision D5).
pub const ARCHIVE_RETENTION_SECS: u64 = 90 * 24 * 60 * 60;
/// Most damaged conversations reported.
const MAX_PROBLEMS: usize = 16;
/// Largest meta file read.
const META_BYTES: usize = 256 * 1024;
const STORE_FILE_BYTES: usize = 4 * 1024;
const FORMAT: u32 = 1;
const TRUNCATED: &str = "\n\n[Cut: the turn was longer than Sorite keeps.]";

/// A conversation's id: lowercase hexadecimal, at most 32 characters
/// (checked for every folder name read back).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ConversationId(String);

impl ConversationId {
    pub fn parse(text: &str) -> Option<Self> {
        let ok = !text.is_empty()
            && text.len() <= 32
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        ok.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ConversationId {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text).ok_or_else(|| "not a conversation id".to_owned())
    }
}

impl From<ConversationId> for String {
    fn from(id: ConversationId) -> String {
        id.0
    }
}

impl std::fmt::Display for ConversationId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a turn is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnKind {
    /// The person's message.
    Prompt,
    /// A model's answer.
    Answer,
    /// A structured plan a model proposed.
    Plan,
    /// The summary of an agent run, written when it ends.
    RunSummary,
    /// A note of Sorite's own (interrupted, provider changed).
    Note,
}

impl TurnKind {
    fn heading(self) -> &'static str {
        match self {
            TurnKind::Prompt => "You",
            TurnKind::Answer => "Assistant",
            TurnKind::Plan => "Plan",
            TurnKind::RunSummary => "Agent run",
            TurnKind::Note => "Note",
        }
    }
}

/// One stored turn. Secret-looking values are redacted before storing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredTurn {
    pub kind: TurnKind,
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub text: String,
}

/// A repository seen when a run started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssociatedRepo {
    pub provider: String,
    pub root: PathBuf,
    /// Branch or revision for people, when the provider knew it.
    pub revision: Option<String>,
    /// A linked working tree (Git worktree) rather than the main one.
    pub linked_worktree: bool,
}

/// Context observed when a run of the conversation started. Shown and
/// used for filtering only; **never** used to authorise anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Association {
    pub at: u64,
    /// The workspace identity (its definition file, else its first
    /// folder).
    pub workspace: String,
    pub roots: Vec<PathBuf>,
    pub repositories: Vec<AssociatedRepo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChunkInfo {
    turns: u32,
    bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    format: u32,
    id: ConversationId,
    title: String,
    created: u64,
    last_activity: u64,
    archived: bool,
    /// Workspace the conversation was created in.
    workspace: String,
    /// `provider/model` chosen for this conversation.
    model: Option<String>,
    associations: Vec<Association>,
    chunks: Vec<ChunkInfo>,
}

impl Meta {
    fn turns(&self) -> u32 {
        self.chunks.iter().map(|c| c.turns).sum()
    }

    fn bytes(&self) -> u64 {
        self.chunks.iter().map(|c| c.bytes).sum()
    }

    /// Checks on a meta file read back (it may not be Sorite's).
    fn valid(&self, folder: &str) -> bool {
        self.format == FORMAT
            && self.id.as_str() == folder
            && self.title.chars().count() <= MAX_TITLE
            && self.workspace.len() <= 4096
            && self.model.as_ref().is_none_or(|m| m.len() <= 256)
            && self.associations.len() <= MAX_ASSOCIATIONS
            && self
                .associations
                .iter()
                .all(|a| a.repositories.len() <= MAX_ASSOCIATED_REPOS && a.roots.len() <= 64)
            && self.chunks.len() <= MAX_TURNS as usize
            && self
                .chunks
                .iter()
                .all(|c| c.turns <= CHUNK_TURNS && c.bytes <= CHUNK_BYTES + MAX_TURN_BYTES as u64)
            && self.turns() <= MAX_TURNS
            && self.bytes() <= MAX_CONVERSATION_BYTES
    }
}

/// What a list shows of one conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    pub id: ConversationId,
    pub title: String,
    pub created: u64,
    pub last_activity: u64,
    pub archived: bool,
    pub workspace: String,
    pub model: Option<String>,
    pub turns: u32,
    pub bytes: u64,
    /// The newest association, if a run has started.
    pub association: Option<Association>,
}

impl From<&Meta> for ConversationSummary {
    fn from(m: &Meta) -> Self {
        Self {
            id: m.id.clone(),
            title: m.title.clone(),
            created: m.created,
            last_activity: m.last_activity,
            archived: m.archived,
            workspace: m.workspace.clone(),
            model: m.model.clone(),
            turns: m.turns(),
            bytes: m.bytes(),
            association: m.associations.last().cloned(),
        }
    }
}

/// One page of turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnPage {
    /// Index of the first turn returned.
    pub start: u32,
    pub turns: Vec<StoredTurn>,
    /// Turns in the conversation.
    pub total: u32,
}

/// Search results.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchResult {
    pub hits: Vec<ConversationSummary>,
    /// The text search stopped at its read budget or the hit limit, so
    /// some matches may be missing.
    pub partial: bool,
}

/// Export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    /// The full record: metadata, associations and turns.
    Json,
    /// Markdown with secret-looking values redacted again with today's
    /// rules, and without workspace, folder, repository or model details.
    Redacted,
}

/// Why a store operation was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("no conversation {0}")]
    Unknown(String),
    #[error("{0}")]
    Full(String),
    #[error("{0}")]
    Invalid(String),
    #[error("could not write the conversation: {0}")]
    Write(String),
    #[error("the conversation's stored turns are damaged: {0}")]
    Damaged(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreFile {
    format: u32,
    /// The single history file of earlier versions was moved in.
    migrated_history: bool,
}

/// A cached chunk: its key, its turns and its size.
type CachedChunk = ((ConversationId, u32), Arc<Vec<StoredTurn>>, usize);

/// Cached chunks: least recently used first.
#[derive(Debug, Default)]
struct ChunkCache {
    entries: VecDeque<CachedChunk>,
    bytes: usize,
}

impl ChunkCache {
    fn get(&mut self, key: &(ConversationId, u32)) -> Option<Arc<Vec<StoredTurn>>> {
        let at = self.entries.iter().position(|(k, ..)| k == key)?;
        let entry = self.entries.remove(at)?;
        let turns = entry.1.clone();
        self.entries.push_back(entry);
        Some(turns)
    }

    fn put(&mut self, key: (ConversationId, u32), turns: Arc<Vec<StoredTurn>>) {
        self.forget(&key);
        let size = turns.iter().map(|t| t.text.len() + 32).sum::<usize>();
        let conversation = key.0.clone();
        self.entries.push_back((key, turns, size));
        self.bytes += size;
        // Per conversation, then in all; the entry just added stays.
        while self.of(&conversation) > CACHE_BYTES_PER_CONVERSATION {
            let Some(at) = self.entries.iter().position(|(k, ..)| k.0 == conversation) else {
                break;
            };
            if at + 1 == self.entries.len() {
                break;
            }
            if let Some((.., size)) = self.entries.remove(at) {
                self.bytes -= size;
            }
        }
        while self.bytes > CACHE_BYTES && self.entries.len() > 1 {
            if let Some((.., size)) = self.entries.pop_front() {
                self.bytes -= size;
            }
        }
    }

    fn of(&self, id: &ConversationId) -> usize {
        self.entries
            .iter()
            .filter(|(k, ..)| &k.0 == id)
            .map(|(.., s)| s)
            .sum()
    }

    fn forget(&mut self, key: &(ConversationId, u32)) {
        if let Some(at) = self.entries.iter().position(|(k, ..)| k == key)
            && let Some((.., size)) = self.entries.remove(at)
        {
            self.bytes -= size;
        }
    }

    fn forget_conversation(&mut self, id: &ConversationId) {
        let bytes = &mut self.bytes;
        self.entries.retain(|(k, _, size)| {
            let keep = &k.0 != id;
            if !keep {
                *bytes -= size;
            }
            keep
        });
    }
}

/// The store. Memory-only when `dir` is `None`.
#[derive(Debug)]
pub(crate) struct ConversationStore {
    dir: Option<PathBuf>,
    metas: BTreeMap<ConversationId, Meta>,
    /// Turns of memory-only conversations (and nothing else).
    memory: BTreeMap<ConversationId, Vec<StoredTurn>>,
    cache: ChunkCache,
    problems: Vec<String>,
    total_bytes: u64,
    counter: u32,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn clean_title(title: &str) -> String {
    // Titles come from the first message: redacted like turns.
    let (title, _) = ide_ai::context::redact(title);
    let line = title.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let text: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE)
        .collect();
    let text = text.trim();
    if text.is_empty() {
        "New conversation".to_owned()
    } else {
        text.to_owned()
    }
}

fn clean_text(text: &str) -> String {
    let (mut text, _) = ide_ai::context::redact(text);
    if text.len() > MAX_TURN_BYTES {
        let mut cut = MAX_TURN_BYTES - TRUNCATED.len();
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str(TRUNCATED);
    }
    text
}

#[cfg(unix)]
fn private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    // An existing folder keeps its mode with `create`; make it private.
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(std::io::Error::other("not a folder"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    if !std::fs::symlink_metadata(path)?.is_dir() {
        return Err(std::io::Error::other("not a folder"));
    }
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        crate::fsio::replace_private_file(path, bytes)
    }
    #[cfg(not(unix))]
    {
        crate::fsio::replace_owned_file(path, bytes)
    }
}

fn chunk_path(dir: &Path, id: &ConversationId, chunk: u32) -> PathBuf {
    dir.join(id.as_str()).join(format!("{chunk}.jsonl"))
}

/// Parse a chunk read back: the first `turns` lines (lines past them are
/// an interrupted append and ignored), each a bounded, known turn.
fn parse_chunk(bytes: &[u8], turns: u32) -> Result<Vec<StoredTurn>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned())?;
    let mut out = Vec::with_capacity(turns as usize);
    for line in text.lines().take(turns as usize) {
        if line.len() > MAX_TURN_BYTES * 2 {
            return Err("a turn is too long".into());
        }
        let turn: StoredTurn = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if turn.text.len() > MAX_TURN_BYTES {
            return Err("a turn is too long".into());
        }
        out.push(turn);
    }
    if out.len() != turns as usize {
        return Err(format!("{} of {turns} turns present", out.len()));
    }
    Ok(out)
}

fn serialise_chunk(turns: &[StoredTurn]) -> String {
    let mut text = String::new();
    for turn in turns {
        if let Ok(line) = serde_json::to_string(turn) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

impl ConversationStore {
    /// Open the store: read every conversation's metadata (bounded),
    /// report damaged ones, apply retention at `now` and move the legacy
    /// history file in once. `dir` `None` keeps everything in memory.
    pub(crate) fn open(
        dir: Option<PathBuf>,
        legacy: Option<ide_ai::conversation::Conversation>,
        workspace: &str,
        now: u64,
    ) -> Self {
        let mut store = Self {
            dir,
            metas: BTreeMap::new(),
            memory: BTreeMap::new(),
            cache: ChunkCache::default(),
            problems: Vec::new(),
            total_bytes: 0,
            counter: 0,
        };
        if let Some(dir) = store.dir.clone() {
            store.load(&dir);
            store.apply_retention(now);
            store.migrate(&dir, legacy, workspace, now);
        }
        store
    }

    fn problem(&mut self, what: String) {
        if self.problems.len() < MAX_PROBLEMS {
            log::warn!("conversation store: {what}");
            self.problems.push(what);
        }
    }

    fn load(&mut self, dir: &Path) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => {
                self.problem(format!("could not list {}: {err}", dir.display()));
                return;
            }
        };
        let mut seen = 0usize;
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_CONVERSATIONS * 2 {
                self.problem("more folders than the store keeps; the rest are not listed".into());
                break;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = ConversationId::parse(name) else {
                continue;
            };
            // A link or a file is never followed or read.
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if self.metas.len() >= MAX_CONVERSATIONS {
                self.problem(
                    "more conversations than the store keeps; the rest are not listed".into(),
                );
                break;
            }
            let path = entry.path().join("meta.json");
            let meta = crate::fsio::read_bounded(&path, META_BYTES)
                .map_err(|e| e.to_string())
                .and_then(|(bytes, _)| {
                    serde_json::from_slice::<Meta>(&bytes).map_err(|e| e.to_string())
                });
            match meta {
                Ok(meta) if meta.valid(name) => {
                    self.total_bytes += meta.bytes();
                    self.metas.insert(id, meta);
                }
                Ok(_) => self.problem(format!("conversation {name}: its record is not valid")),
                Err(err) => self.problem(format!("conversation {name}: {err}")),
            }
        }
    }

    /// Remove archived conversations whose last activity is older than
    /// [`ARCHIVE_RETENTION_SECS`]. Returns how many went.
    pub(crate) fn apply_retention(&mut self, now: u64) -> usize {
        let expired: Vec<ConversationId> = self
            .metas
            .values()
            .filter(|m| m.archived && now.saturating_sub(m.last_activity) > ARCHIVE_RETENTION_SECS)
            .map(|m| m.id.clone())
            .collect();
        let mut removed = 0;
        for id in expired {
            if self.delete(&id).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    fn migrate(
        &mut self,
        dir: &Path,
        legacy: Option<ide_ai::conversation::Conversation>,
        workspace: &str,
        now: u64,
    ) {
        let marker = dir.join("store.json");
        let state = crate::fsio::read_bounded(&marker, STORE_FILE_BYTES)
            .ok()
            .and_then(|(bytes, _)| serde_json::from_slice::<StoreFile>(&bytes).ok());
        if state.is_some_and(|s| s.migrated_history) {
            return;
        }
        // Nothing to move: no marker either. Writing it durably (a flushed
        // temporary file and a rename) on the owner thread is what made
        // the first activation slow on Windows (P4-006 checkpoint run).
        let Some(legacy) = legacy.filter(|c| !c.is_empty()) else {
            return;
        };
        let title = legacy
            .turns()
            .next()
            .map_or_else(|| "Earlier chat".to_owned(), |t| clean_title(&t.question));
        let Ok(id) = self.create(&format!("Earlier chat: {title}"), workspace, now) else {
            return;
        };
        for turn in legacy.turns() {
            let ok = self
                .append(&id, TurnKind::Prompt, &turn.question, now)
                .is_ok()
                && self
                    .append(&id, TurnKind::Answer, &turn.answer, now)
                    .is_ok();
            if !ok {
                // Keep the marker unwritten: the move is tried again,
                // into a fresh conversation, next time.
                let _ = self.delete(&id);
                return;
            }
        }
        let file = StoreFile {
            format: FORMAT,
            migrated_history: true,
        };
        if let Ok(text) = serde_json::to_vec(&file)
            && let Err(err) = write_private(&marker, &text)
        {
            self.problem(format!("could not record the history move: {err}"));
        }
    }

    pub(crate) fn persistent(&self) -> bool {
        self.dir.is_some()
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    pub(crate) fn cache_bytes(&self) -> usize {
        self.cache.bytes
    }

    pub(crate) fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    fn new_id(&mut self, now: u64) -> ConversationId {
        loop {
            self.counter = self.counter.wrapping_add(1);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let id = ConversationId(format!(
                "{now:010x}{nanos:08x}{:04x}",
                self.counter & 0xffff
            ));
            let taken = self.metas.contains_key(&id)
                || self
                    .dir
                    .as_ref()
                    .is_some_and(|d| std::fs::symlink_metadata(d.join(id.as_str())).is_ok());
            if !taken {
                return id;
            }
        }
    }

    fn save_meta(&self, meta: &Meta) -> Result<(), StoreError> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let folder = dir.join(meta.id.as_str());
        private_dir(dir)
            .and_then(|()| private_dir(&folder))
            .map_err(|e| StoreError::Write(e.to_string()))?;
        let bytes =
            serde_json::to_vec_pretty(meta).map_err(|e| StoreError::Write(e.to_string()))?;
        write_private(&folder.join("meta.json"), &bytes)
            .map_err(|e| StoreError::Write(e.to_string()))
    }

    /// A new, empty conversation.
    pub(crate) fn create(
        &mut self,
        title: &str,
        workspace: &str,
        now: u64,
    ) -> Result<ConversationId, StoreError> {
        if self.metas.len() >= MAX_CONVERSATIONS {
            return Err(StoreError::Full(format!(
                "Sorite keeps at most {MAX_CONVERSATIONS} conversations; delete some first"
            )));
        }
        let id = self.new_id(now);
        let meta = Meta {
            format: FORMAT,
            id: id.clone(),
            title: clean_title(title),
            created: now,
            last_activity: now,
            archived: false,
            workspace: workspace.chars().take(4096).collect(),
            model: None,
            associations: Vec::new(),
            chunks: Vec::new(),
        };
        self.save_meta(&meta)?;
        if self.dir.is_none() {
            self.memory.insert(id.clone(), Vec::new());
        }
        self.metas.insert(id.clone(), meta);
        Ok(id)
    }

    fn meta(&self, id: &ConversationId) -> Result<&Meta, StoreError> {
        self.metas
            .get(id)
            .ok_or_else(|| StoreError::Unknown(id.to_string()))
    }

    /// Append one turn (redacted and bounded first).
    pub(crate) fn append(
        &mut self,
        id: &ConversationId,
        kind: TurnKind,
        text: &str,
        now: u64,
    ) -> Result<(), StoreError> {
        let meta = self.meta(id)?.clone();
        let turn = StoredTurn {
            kind,
            at: now,
            text: clean_text(text),
        };
        let size = turn.text.len() as u64;
        if meta.turns() >= MAX_TURNS || meta.bytes() + size > MAX_CONVERSATION_BYTES {
            return Err(StoreError::Full(
                "this conversation is as long as Sorite keeps; start a new one".into(),
            ));
        }
        if self.total_bytes + size > MAX_TOTAL_BYTES {
            return Err(StoreError::Full(
                "the conversation store is full; delete conversations to make room".into(),
            ));
        }
        let mut next = meta.clone();
        next.last_activity = now;
        let open = next
            .chunks
            .last()
            .is_some_and(|c| c.turns < CHUNK_TURNS && c.bytes < CHUNK_BYTES);
        if !open {
            next.chunks.push(ChunkInfo::default());
        }
        let chunk = (next.chunks.len() - 1) as u32;
        if let Some(dir) = self.dir.clone() {
            let mut turns = if open {
                self.chunk(id, &meta, chunk)?.as_ref().clone()
            } else {
                Vec::new()
            };
            turns.push(turn);
            let folder = dir.join(id.as_str());
            private_dir(&folder).map_err(|e| StoreError::Write(e.to_string()))?;
            write_private(
                &chunk_path(&dir, id, chunk),
                serialise_chunk(&turns).as_bytes(),
            )
            .map_err(|e| StoreError::Write(e.to_string()))?;
            if let Some(info) = next.chunks.last_mut() {
                info.turns += 1;
                info.bytes += size;
            }
            // The chunk holds the turn; the record says how many count,
            // so a failure here leaves the conversation as it was.
            self.save_meta(&next)?;
            self.cache.put((id.clone(), chunk), Arc::new(turns));
        } else {
            if let Some(info) = next.chunks.last_mut() {
                info.turns += 1;
                info.bytes += size;
            }
            self.memory.entry(id.clone()).or_default().push(turn);
        }
        self.total_bytes += size;
        self.metas.insert(id.clone(), next);
        Ok(())
    }

    fn chunk(
        &mut self,
        id: &ConversationId,
        meta: &Meta,
        chunk: u32,
    ) -> Result<Arc<Vec<StoredTurn>>, StoreError> {
        let key = (id.clone(), chunk);
        if let Some(turns) = self.cache.get(&key) {
            return Ok(turns);
        }
        let turns = Arc::new(self.read_chunk(id, meta, chunk)?);
        self.cache.put(key, turns.clone());
        Ok(turns)
    }

    fn read_chunk(
        &self,
        id: &ConversationId,
        meta: &Meta,
        chunk: u32,
    ) -> Result<Vec<StoredTurn>, StoreError> {
        let info = meta
            .chunks
            .get(chunk as usize)
            .copied()
            .ok_or_else(|| StoreError::Damaged(format!("chunk {chunk} is missing")))?;
        let Some(dir) = &self.dir else {
            let all = self.memory.get(id).map(Vec::as_slice).unwrap_or_default();
            let start: u32 = meta.chunks[..chunk as usize].iter().map(|c| c.turns).sum();
            return Ok(all
                .iter()
                .skip(start as usize)
                .take(info.turns as usize)
                .cloned()
                .collect());
        };
        // Turns are JSON lines: allow for escaping and the interrupted
        // append past the counted turns.
        let limit = (CHUNK_BYTES as usize + MAX_TURN_BYTES) * 2 + 64 * 1024;
        let (bytes, _) = crate::fsio::read_bounded(&chunk_path(dir, id, chunk), limit)
            .map_err(|e| StoreError::Damaged(format!("chunk {chunk}: {e}")))?;
        parse_chunk(&bytes, info.turns)
            .map_err(|e| StoreError::Damaged(format!("chunk {chunk}: {e}")))
    }

    /// Turns `start..start + count` (at most [`MAX_PAGE`]); only the
    /// chunks they are in are read.
    pub(crate) fn turns(
        &mut self,
        id: &ConversationId,
        start: u32,
        count: usize,
    ) -> Result<TurnPage, StoreError> {
        let meta = self.meta(id)?.clone();
        let total = meta.turns();
        let end = start.saturating_add(count.min(MAX_PAGE) as u32).min(total);
        let mut out = Vec::new();
        let mut first = 0u32;
        for (n, info) in meta.chunks.iter().enumerate() {
            let last = first + info.turns;
            if last > start && first < end {
                let turns = self.chunk(id, &meta, n as u32)?;
                let from = start.saturating_sub(first) as usize;
                let to = (end - first).min(info.turns) as usize;
                out.extend(turns[from..to].iter().cloned());
            }
            first = last;
            if first >= end {
                break;
            }
        }
        Ok(TurnPage {
            start: start.min(total),
            turns: out,
            total,
        })
    }

    pub(crate) fn summary(&self, id: &ConversationId) -> Option<ConversationSummary> {
        self.metas.get(id).map(ConversationSummary::from)
    }

    /// Conversations, newest activity first.
    pub(crate) fn list(&self, archived: bool, workspace: Option<&str>) -> Vec<ConversationSummary> {
        let mut list: Vec<ConversationSummary> = self
            .metas
            .values()
            .filter(|m| m.archived == archived)
            .filter(|m| workspace.is_none_or(|w| m.workspace == w))
            .map(ConversationSummary::from)
            .collect();
        list.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then_with(|| b.id.cmp(&a.id))
        });
        list
    }

    fn update(
        &mut self,
        id: &ConversationId,
        change: impl FnOnce(&mut Meta),
    ) -> Result<(), StoreError> {
        let mut next = self.meta(id)?.clone();
        change(&mut next);
        self.save_meta(&next)?;
        self.metas.insert(id.clone(), next);
        Ok(())
    }

    pub(crate) fn rename(&mut self, id: &ConversationId, title: &str) -> Result<(), StoreError> {
        let title = clean_title(title);
        self.update(id, |m| m.title = title)
    }

    /// Archive, or reopen (`false`). Reopening counts as activity.
    pub(crate) fn set_archived(
        &mut self,
        id: &ConversationId,
        archived: bool,
        now: u64,
    ) -> Result<(), StoreError> {
        self.update(id, |m| {
            m.archived = archived;
            if !archived {
                m.last_activity = now;
            }
        })
    }

    pub(crate) fn set_model(
        &mut self,
        id: &ConversationId,
        model: Option<String>,
    ) -> Result<(), StoreError> {
        if model
            .as_ref()
            .is_some_and(|m| m.len() > 256 || !m.contains('/'))
        {
            return Err(StoreError::Invalid(
                "a model is chosen as provider/model".into(),
            ));
        }
        self.update(id, |m| m.model = model)
    }

    pub(crate) fn associate(
        &mut self,
        id: &ConversationId,
        mut association: Association,
    ) -> Result<(), StoreError> {
        association.roots.truncate(64);
        association.repositories.truncate(MAX_ASSOCIATED_REPOS);
        self.update(id, |m| {
            if m.associations.len() >= MAX_ASSOCIATIONS {
                m.associations.remove(0);
            }
            m.associations.push(association);
        })
    }

    /// Delete a conversation and its files.
    pub(crate) fn delete(&mut self, id: &ConversationId) -> Result<(), StoreError> {
        let meta = self.meta(id)?.clone();
        if let Some(dir) = &self.dir {
            let folder = dir.join(id.as_str());
            // Only a real folder of the store is removed, never a link.
            match std::fs::symlink_metadata(&folder) {
                Ok(m) if m.is_dir() => {
                    std::fs::remove_dir_all(&folder)
                        .map_err(|e| StoreError::Write(e.to_string()))?;
                }
                Ok(_) => {
                    return Err(StoreError::Invalid(
                        "the conversation folder is not a folder".into(),
                    ));
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(StoreError::Write(err.to_string())),
            }
        }
        self.cache.forget_conversation(id);
        self.memory.remove(id);
        self.total_bytes = self.total_bytes.saturating_sub(meta.bytes());
        self.metas.remove(id);
        Ok(())
    }

    /// Titles always; turn text too when `text` is set, reading at most
    /// [`SEARCH_READ_BYTES`] (without filling the cache).
    pub(crate) fn search(&self, query: &str, text: bool, workspace: Option<&str>) -> SearchResult {
        let needle = query.trim().to_lowercase();
        let mut result = SearchResult::default();
        if needle.is_empty() || needle.len() > 512 {
            return result;
        }
        let mut read = 0u64;
        let mut candidates: Vec<&Meta> = self
            .metas
            .values()
            .filter(|m| workspace.is_none_or(|w| m.workspace == w))
            .collect();
        candidates.sort_by_key(|m| std::cmp::Reverse(m.last_activity));
        for meta in candidates {
            if result.hits.len() >= MAX_SEARCH_HITS {
                result.partial = true;
                break;
            }
            let mut hit = meta.title.to_lowercase().contains(&needle);
            if !hit && text {
                for n in 0..meta.chunks.len() as u32 {
                    if read + meta.chunks[n as usize].bytes > SEARCH_READ_BYTES {
                        result.partial = true;
                        break;
                    }
                    read += meta.chunks[n as usize].bytes;
                    let Ok(turns) = self.read_chunk(&meta.id, meta, n) else {
                        continue;
                    };
                    if turns
                        .iter()
                        .any(|t| t.text.to_lowercase().contains(&needle))
                    {
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                result.hits.push(ConversationSummary::from(meta));
            }
        }
        result
    }

    /// The whole conversation in `format`. Bounded by the conversation's
    /// own bounds; reads without filling the cache.
    /// Export conversation `id` to `dest`, a new file the person chose;
    /// an existing file is never replaced.
    pub(crate) fn export_to(
        &self,
        id: &ConversationId,
        format: ExportFormat,
        dest: &Path,
    ) -> Result<(), String> {
        let text = self.export(id, format).map_err(|e| e.to_string())?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    format!("{} exists; choose another name", dest.display())
                }
                _ => format!("could not write {}: {e}", dest.display()),
            })?;
        std::io::Write::write_all(&mut file, text.as_bytes())
            .map_err(|e| format!("could not write {}: {e}", dest.display()))
    }

    pub(crate) fn export(
        &self,
        id: &ConversationId,
        format: ExportFormat,
    ) -> Result<String, StoreError> {
        let meta = self.meta(id)?;
        let mut turns = Vec::with_capacity(meta.turns() as usize);
        for n in 0..meta.chunks.len() as u32 {
            turns.extend(self.read_chunk(id, meta, n)?);
        }
        match format {
            ExportFormat::Json => {
                #[derive(Serialize)]
                struct Export<'a> {
                    format: u32,
                    conversation: &'a Meta,
                    turns: &'a [StoredTurn],
                }
                serde_json::to_string_pretty(&Export {
                    format: FORMAT,
                    conversation: meta,
                    turns: &turns,
                })
                .map_err(|e| StoreError::Write(e.to_string()))
            }
            ExportFormat::Markdown | ExportFormat::Redacted => {
                let redacted = format == ExportFormat::Redacted;
                let mut out = format!("# {}\n\n", meta.title);
                if !redacted {
                    if let Some(model) = &meta.model {
                        out.push_str(&format!("Model: {model}\n\n"));
                    }
                    if !meta.workspace.is_empty() {
                        out.push_str(&format!("Workspace: {}\n\n", meta.workspace));
                    }
                }
                for turn in &turns {
                    let text = if redacted {
                        ide_ai::context::redact(&turn.text).0
                    } else {
                        turn.text.clone()
                    };
                    out.push_str(&format!(
                        "## {}\n\n{}\n\n",
                        turn.kind.heading(),
                        text.trim_end()
                    ));
                }
                Ok(out)
            }
        }
    }
}

impl Subsystem for ConversationStore {
    // Every write finishes before its call returns; nothing runs between
    // turns, so there is nothing to poll or stop.
    fn poll(&mut self, _cx: &mut Cx<'_>) {}
}

/// The time the store uses (seconds since the Unix epoch).
pub(crate) fn now() -> u64 {
    now_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_short_lowercase_hex_only() {
        assert!(ConversationId::parse("0a1b").is_some());
        for bad in ["", "A1", "../x", "g", &"a".repeat(33), "a b"] {
            assert!(ConversationId::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_cache_keeps_its_bounds_and_the_newest_chunk() {
        let mut cache = ChunkCache::default();
        let big = |n: usize| {
            Arc::new(vec![StoredTurn {
                kind: TurnKind::Answer,
                at: 0,
                text: "x".repeat(n),
            }])
        };
        let a = ConversationId("a".into());
        for n in 0..20 {
            cache.put((a.clone(), n), big(1024 * 1024));
        }
        assert!(cache.of(&a) <= CACHE_BYTES_PER_CONVERSATION + 64);
        for c in 0..40u32 {
            let id = ConversationId(format!("{c:x}0"));
            cache.put((id, 0), big(1024 * 1024));
        }
        assert!(cache.bytes <= CACHE_BYTES + 64);
        assert!(cache.get(&(ConversationId("270".into()), 0)).is_some());
    }

    #[test]
    fn titles_and_turns_are_cleaned_and_bounded() {
        assert_eq!(clean_title("\n\n  Fix the build\nmore"), "Fix the build");
        assert_eq!(clean_title("   "), "New conversation");
        assert_eq!(clean_title(&"t".repeat(500)).chars().count(), MAX_TITLE);
        let long = clean_text(&"y".repeat(MAX_TURN_BYTES + 10));
        assert!(long.len() <= MAX_TURN_BYTES);
        assert!(long.ends_with(TRUNCATED));
    }

    #[test]
    fn chunks_read_back_are_checked() {
        let turn = StoredTurn {
            kind: TurnKind::Prompt,
            at: 1,
            text: "hi".into(),
        };
        let text = serialise_chunk(&[turn.clone(), turn.clone()]);
        assert_eq!(parse_chunk(text.as_bytes(), 2).unwrap().len(), 2);
        // An interrupted append past the counted turns is ignored.
        assert_eq!(
            parse_chunk(format!("{text}{{\"kind\"").as_bytes(), 2)
                .unwrap()
                .len(),
            2
        );
        assert!(parse_chunk(text.as_bytes(), 3).is_err(), "missing turns");
        assert!(
            parse_chunk(
                b"{\"kind\":\"prompt\",\"at\":1,\"text\":\"x\",\"grant\":1}\n",
                1
            )
            .is_err()
        );
        assert!(parse_chunk(b"\xff\xfe", 1).is_err());
    }
}
