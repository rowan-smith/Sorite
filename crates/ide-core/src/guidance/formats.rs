//! What the known guidance formats mean to Sorite (P4-035A).
//!
//! Three published formats, as read on 2026-12-25: `AGENTS.md`
//! (<https://agents.md/>, plain Markdown without fields), Agent Skills
//! (<https://agentskills.io/specification>) and Claude Code's project files
//! (<https://code.claude.com/docs/en/skills>, `/sub-agents`). The front
//! matter is parsed by the shared structured-data parser: bounded, no
//! aliases expanded, no tags interpreted.
//!
//! A field is a statement of the file, never an instruction to Sorite.
//! Fields that would change permissions, run a hook or a command, start a
//! server or choose a model are listed as **not used** and stay text.

use ide_languages::structured::{Analysis, Format, Kind, Limits, Severity, analyze};

/// Most bytes read for a file's metadata.
pub const MAX_METADATA_BYTES: usize = 16 * 1024;
/// Most bytes of a description kept.
pub const MAX_DESCRIPTION_BYTES: usize = 8 * 1024;
/// Longest skill name (Agent Skills).
const MAX_SKILL_NAME: usize = 64;
/// Longest skill description (Agent Skills), in characters.
const MAX_SKILL_DESCRIPTION: usize = 1024;
/// Longest agent name (Claude Code subagents).
const MAX_AGENT_NAME: usize = 256;
/// Most entries kept of a list field, and most fields shown.
const MAX_LIST: usize = 64;
/// Longest field value shown.
const MAX_VALUE_CHARS: usize = 200;

/// What a file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GuidanceKind {
    /// An agent definition: configuration, never a run.
    Agent,
    Skill,
    /// Instructions for everything below a folder.
    Instructions,
}

impl GuidanceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Agent => "Agent definition",
            Self::Skill => "Skill",
            Self::Instructions => "Instructions",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Skill => "skill",
            Self::Instructions => "instructions",
        }
    }
}

/// The convention a file follows, found from its path alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GuidanceFormat {
    /// `AGENTS.md`, at any level.
    AgentsMd,
    /// `CLAUDE.md` or `.claude/CLAUDE.md`, at any level.
    ClaudeMd,
    /// `.skills/<name>/SKILL.md`.
    RepositorySkill,
    /// `.claude/skills/<name>/SKILL.md`.
    ClaudeSkill,
    /// `.claude/agents/**/*.md`.
    ClaudeAgent,
}

impl GuidanceFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::AgentsMd => "AGENTS.md",
            Self::ClaudeMd => "CLAUDE.md (written for Claude Code)",
            Self::RepositorySkill => "Agent Skill in .skills",
            Self::ClaudeSkill => "Claude Code skill",
            Self::ClaudeAgent => "Claude Code subagent",
        }
    }

    pub fn kind(self) -> GuidanceKind {
        match self {
            Self::AgentsMd | Self::ClaudeMd => GuidanceKind::Instructions,
            Self::RepositorySkill | Self::ClaudeSkill => GuidanceKind::Skill,
            Self::ClaudeAgent => GuidanceKind::Agent,
        }
    }

    pub(super) fn id_prefix(self) -> &'static str {
        self.kind().key()
    }
}

/// The format of the file at `parts` (the components of its path inside
/// the folder) and how many of them name the folder it applies to. Names
/// are matched exactly: another case is another file on most systems.
pub(super) fn recognise(parts: &[&str]) -> Option<(GuidanceFormat, usize)> {
    let (name, dirs) = parts.split_last()?;
    let scope = |inner: usize| dirs.len() - inner;
    match *name {
        "AGENTS.md" => return Some((GuidanceFormat::AgentsMd, dirs.len())),
        "CLAUDE.md" => {
            let inner = usize::from(dirs.last() == Some(&".claude"));
            return Some((GuidanceFormat::ClaudeMd, scope(inner)));
        }
        _ => {}
    }
    if *name == "SKILL.md" {
        return match dirs {
            [.., ".skills", _] => Some((GuidanceFormat::RepositorySkill, scope(2))),
            [.., ".claude", "skills", _] => Some((GuidanceFormat::ClaudeSkill, scope(3))),
            _ => None,
        };
    }
    if name.ends_with(".md") {
        let at = dirs.windows(2).rposition(|w| w == [".claude", "agents"])?;
        return Some((GuidanceFormat::ClaudeAgent, at));
    }
    None
}

/// Whether agent files are looked for right in this folder (`parts` of
/// its path), so that a file added there is one: `.skills` and each skill,
/// `.claude`, its `skills` and each of them, and its `agents` with
/// everything in it.
pub(super) fn holds_guidance(parts: &[&str]) -> bool {
    match parts {
        [.., ".skills" | ".claude"] | [.., ".skills", _] => true,
        [.., ".claude", "skills"] | [.., ".claude", "skills", _] => true,
        _ => parts.windows(2).any(|w| w == [".claude", "agents"]),
    }
}

/// Whether a changed path can change the catalogue.
pub(super) fn may_be_guidance(path: &std::path::Path) -> bool {
    let named = path.file_name().is_some_and(|n| {
        ["AGENTS.md", "CLAUDE.md", "SKILL.md", ".claude", ".skills"]
            .iter()
            .any(|k| n == *k)
    });
    named
        || path
            .components()
            .any(|c| c.as_os_str() == ".claude" || c.as_os_str() == ".skills")
}

/// What Sorite does with a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldUse {
    /// Read and shown for what it means.
    Shown,
    /// Belongs to another client: kept as text, never acted on.
    NotUsed,
    /// Not a field of the format.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// Cut to a bounded length; a nested value is only described.
    pub value: String,
    pub usage: FieldUse,
}

/// How serious a finding about a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingLevel {
    /// Worth knowing; the file is fine.
    Note,
    /// The file departs from its format.
    Warning,
    /// The file cannot be used as what it claims to be.
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub level: FindingLevel,
    pub text: String,
}

impl Finding {
    pub(super) fn note(text: impl Into<String>) -> Self {
        Self::of(FindingLevel::Note, text)
    }

    pub(super) fn warning(text: impl Into<String>) -> Self {
        Self::of(FindingLevel::Warning, text)
    }

    pub(super) fn error(text: impl Into<String>) -> Self {
        Self::of(FindingLevel::Error, text)
    }

    fn of(level: FindingLevel, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
        }
    }
}

/// What a file's beginning says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Metadata {
    pub name: Option<String>,
    pub description: String,
    pub fields: Vec<Field>,
    /// Tools the file asks for or refuses, as written.
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub model: Option<String>,
    pub findings: Vec<Finding>,
}

fn field_use(format: GuidanceFormat, name: &str) -> FieldUse {
    use GuidanceFormat as F;
    let shown: &[&str] = match format {
        F::AgentsMd | F::ClaudeMd => &[],
        F::RepositorySkill => &[
            "name",
            "description",
            "license",
            "compatibility",
            "metadata",
            "allowed-tools",
        ],
        F::ClaudeSkill => &[
            "name",
            "description",
            "when_to_use",
            "license",
            "compatibility",
            "metadata",
            "allowed-tools",
            "disallowed-tools",
            "model",
        ],
        F::ClaudeAgent => &[
            "name",
            "description",
            "tools",
            "disallowedTools",
            "model",
            "skills",
        ],
    };
    // Only Claude Code acts on these; several would widen what may run.
    let other_client: &[&str] = match format {
        F::AgentsMd | F::ClaudeMd | F::RepositorySkill => &[],
        F::ClaudeSkill => &[
            "argument-hint",
            "arguments",
            "disable-model-invocation",
            "user-invocable",
            "effort",
            "context",
            "agent",
            "background",
            "hooks",
            "paths",
            "shell",
        ],
        F::ClaudeAgent => &[
            "permissionMode",
            "maxTurns",
            "autoCompactWindow",
            "mcpServers",
            "hooks",
            "memory",
            "background",
            "omitClaudeMd",
            "effort",
            "isolation",
            "color",
            "initialPrompt",
            "experimental",
        ],
    };
    if shown.contains(&name) {
        FieldUse::Shown
    } else if other_client.contains(&name) {
        FieldUse::NotUsed
    } else {
        FieldUse::Unknown
    }
}

/// One line of `text`, at most `max` characters, control characters out.
pub(super) fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut count = 0usize;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        if count >= max {
            out.push('…');
            return out;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
            count += 1;
        }
        out.push(c);
        count += 1;
    }
    out
}

fn cut_bytes(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The scalar text of `node`; `None` for a list, a map or an alias.
fn scalar(a: &Analysis, node: usize) -> Option<&str> {
    let n = &a.nodes[node];
    (!n.kind.is_container() && n.kind != Kind::Alias)
        .then(|| n.value.as_deref().unwrap_or_default().trim())
}

/// A list field: a YAML list of names, or one string of names separated by
/// commas (and spaces when `spaces`). A space inside parentheses belongs
/// to the name (`Bash(git push *)`).
fn list(a: &Analysis, node: usize, spaces: bool) -> Vec<String> {
    let n = &a.nodes[node];
    let mut out: Vec<String> = Vec::new();
    if n.kind == Kind::Array {
        out.extend(
            n.children
                .iter()
                .filter_map(|&c| scalar(a, c))
                .map(str::to_owned),
        );
    } else if let Some(text) = scalar(a, node) {
        let mut depth = 0usize;
        let mut word = String::new();
        for c in text.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 && (c == ',' || (spaces && c.is_whitespace())) {
                out.push(std::mem::take(&mut word));
            } else {
                word.push(c);
            }
        }
        out.push(word);
    }
    out.iter()
        .map(|s| one_line(s, MAX_VALUE_CHARS))
        .filter(|s| !s.is_empty())
        .take(MAX_LIST)
        .collect()
}

/// The first line of prose of `text` (front matter already removed):
/// headings, fences and quotes are skipped.
fn first_prose(text: &str) -> String {
    let mut fenced = false;
    text.lines()
        .map(str::trim)
        .find(|l| {
            if l.starts_with("```") || l.starts_with("~~~") {
                fenced = !fenced;
                return false;
            }
            !fenced && !l.is_empty() && !l.starts_with(['#', '<', '>', '|', '!'])
        })
        .map(|l| one_line(l, MAX_VALUE_CHARS))
        .unwrap_or_default()
}

fn skill_name_problem(name: &str, folder: &str) -> Option<String> {
    if name.chars().count() > MAX_SKILL_NAME {
        return Some(format!(
            "the name is longer than {MAX_SKILL_NAME} characters"
        ));
    }
    let plain = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !plain || name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return Some(
            "the name may only have lowercase letters, digits and single hyphens between them"
                .into(),
        );
    }
    (name != folder).then(|| format!("the name differs from its folder, `{folder}`"))
}

/// Read what `head` says: the first [`MAX_METADATA_BYTES`] of a file, or
/// all of it when `whole`. `own_name` is the folder of a skill or the file
/// name of an agent.
pub(super) fn read_metadata(
    format: GuidanceFormat,
    head: &str,
    whole: bool,
    own_name: &str,
) -> Metadata {
    let mut out = Metadata::default();
    let head = head.strip_prefix('\u{feff}').unwrap_or(head);
    if format.kind() == GuidanceKind::Instructions {
        out.description = first_prose(head);
        return out;
    }
    let limits = Limits {
        max_depth: 16,
        max_nodes: 2_000,
        max_problems: 8,
        max_scalar: MAX_DESCRIPTION_BYTES,
        max_aliases: 32,
    };
    let a = analyze(Format::Markdown, head, limits);
    let front = a.markdown.as_deref().and_then(|m| m.front_matter);
    let Some(front) = front else {
        let opened = head.lines().next().is_some_and(|l| l.trim_end() == "---");
        out.findings.push(Finding::error(if opened && !whole {
            format!(
                "its metadata is larger than {} KiB and was not read",
                MAX_METADATA_BYTES / 1024
            )
        } else if opened {
            "its metadata block is not closed with `---`".to_owned()
        } else {
            "it has no metadata block (`---`) with a name and a description".to_owned()
        }));
        out.description = first_prose(head);
        return out;
    };
    if front.format != Format::Yaml {
        out.findings.push(Finding::error(
            "its metadata must be YAML between `---` lines",
        ));
        return out;
    }
    for p in a.problems.iter().filter(|p| p.severity == Severity::Error) {
        out.findings.push(Finding::error(format!(
            "metadata: {}",
            one_line(&p.message, MAX_VALUE_CHARS)
        )));
    }
    if a.truncated {
        out.findings.push(Finding::error(
            "its metadata is too deep or too long to read",
        ));
    }
    let root = a.documents.first().copied();
    let Some(root) = root.filter(|&r| a.nodes[r].kind == Kind::Object) else {
        if out.findings.is_empty() {
            out.findings.push(Finding::error(
                "its metadata is not a list of `name: value` fields",
            ));
        }
        return out;
    };
    let mut description = String::new();
    for &child in a.nodes[root].children.iter().take(MAX_LIST) {
        let Some(key) = a.nodes[child].key.as_ref() else {
            continue;
        };
        let name = key.name.as_str();
        let usage = field_use(format, name);
        if a.nodes[child].tag.is_some() || a.nodes[child].kind == Kind::Alias {
            out.findings.push(Finding::warning(format!(
                "`{}` uses a YAML tag or alias, which is not read",
                one_line(name, 40)
            )));
        }
        let value = match (scalar(&a, child), a.nodes[child].kind) {
            (Some(text), _) => one_line(text, MAX_VALUE_CHARS),
            (None, Kind::Array) => list(&a, child, false).join(", "),
            (None, Kind::Alias) => "an alias".into(),
            _ => format!("{} entries", a.nodes[child].children.len()),
        };
        match name {
            "name" => {
                out.name = scalar(&a, child)
                    .map(|n| one_line(n, MAX_AGENT_NAME))
                    .filter(|n| !n.is_empty());
            }
            "description" => {
                if let Some(text) = scalar(&a, child) {
                    if text.chars().count() > MAX_SKILL_DESCRIPTION
                        && format.kind() == GuidanceKind::Skill
                    {
                        out.findings.push(Finding::warning(format!(
                            "the description is longer than {MAX_SKILL_DESCRIPTION} characters"
                        )));
                    }
                    description = cut_bytes(text, MAX_DESCRIPTION_BYTES).to_owned();
                }
            }
            "tools" | "disallowedTools" if format == GuidanceFormat::ClaudeAgent => {
                out.tools.extend(list(&a, child, false));
            }
            "allowed-tools" | "disallowed-tools" if usage == FieldUse::Shown => {
                out.tools.extend(list(&a, child, true));
            }
            "skills" if format == GuidanceFormat::ClaudeAgent => {
                out.skills = list(&a, child, false);
            }
            "model" if usage == FieldUse::Shown => {
                out.model = Some(value.clone()).filter(|v| !v.is_empty());
            }
            _ => {}
        }
        out.fields.push(Field {
            name: one_line(name, 64),
            value,
            usage,
        });
    }
    out.tools.truncate(MAX_LIST);
    if a.nodes[root].children.len() > MAX_LIST {
        out.findings.push(Finding::warning(format!(
            "only the first {MAX_LIST} fields were read"
        )));
    }
    match (&out.name, format) {
        (None, GuidanceFormat::ClaudeAgent) => out.findings.push(Finding::error(
            "it has no `name`, so it is documentation and not an agent definition",
        )),
        (None, _) => out.findings.push(Finding::warning(format!(
            "it has no `name`; its folder's name, `{}`, is shown",
            one_line(own_name, 64)
        ))),
        (Some(name), GuidanceFormat::ClaudeAgent) => {
            if name.contains(':') || name.starts_with('-') {
                out.findings.push(Finding::error(
                    "an agent's name cannot contain `:` or start with `-`",
                ));
            }
        }
        (Some(name), _) => {
            if let Some(problem) = skill_name_problem(name, own_name) {
                out.findings.push(Finding::warning(problem));
            }
        }
    }
    if description.is_empty() {
        out.findings.push(Finding::warning(
            "it has no `description`, which says when to use it",
        ));
        let body = head.char_indices().nth(front.block().end);
        description = first_prose(body.map_or("", |(at, _)| &head[at..]));
    }
    out.description = description;
    for field in out.fields.iter().filter(|f| f.usage == FieldUse::Unknown) {
        out.findings.push(Finding::note(format!(
            "`{}` is not a field of this format",
            field.name
        )));
    }
    out
}

/// What the whole text holds that another client would act on and Sorite
/// leaves as text.
pub(super) fn read_body(format: GuidanceFormat, text: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    if text.trim().is_empty() {
        out.push(Finding::warning("the file is empty"));
        return out;
    }
    let commands = text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("```!") || l.contains("!`")
    });
    if commands && format == GuidanceFormat::ClaudeSkill {
        out.push(Finding::note(
            "commands written as !`…` are text here; Sorite never runs them",
        ));
    }
    if matches!(
        format,
        GuidanceFormat::ClaudeSkill | GuidanceFormat::ClaudeAgent
    ) && (text.contains("$ARGUMENTS") || text.contains("${CLAUDE_"))
    {
        out.push(Finding::note(
            "placeholders such as $ARGUMENTS stay as written; Sorite does not fill them in",
        ));
    }
    if format == GuidanceFormat::ClaudeMd && imports(text) {
        out.push(Finding::note(
            "it imports other files with `@path`; Sorite does not follow them",
        ));
    }
    out
}

/// Whether a line outside code names a file as `@path`.
fn imports(text: &str) -> bool {
    let mut fenced = false;
    text.lines().any(|line| {
        let l = line.trim_start();
        if l.starts_with("```") || l.starts_with("~~~") {
            fenced = !fenced;
            return false;
        }
        !fenced
            && l.split_whitespace().any(|w| {
                w.strip_prefix('@')
                    .is_some_and(|p| p.contains(['/', '.']) && !p.contains('@'))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(path: &str) -> Vec<&str> {
        path.split('/').collect()
    }

    fn levels(m: &Metadata) -> Option<FindingLevel> {
        m.findings.iter().map(|f| f.level).max()
    }

    #[test]
    fn known_paths_and_the_folder_they_apply_to() {
        use GuidanceFormat as F;
        for (path, format, scope) in [
            ("AGENTS.md", F::AgentsMd, 0),
            ("crates/a/AGENTS.md", F::AgentsMd, 2),
            ("CLAUDE.md", F::ClaudeMd, 0),
            ("app/.claude/CLAUDE.md", F::ClaudeMd, 1),
            (".skills/testing/SKILL.md", F::RepositorySkill, 0),
            ("app/.claude/skills/x/SKILL.md", F::ClaudeSkill, 1),
            (".claude/agents/review.md", F::ClaudeAgent, 0),
            ("app/.claude/agents/team/review.md", F::ClaudeAgent, 1),
        ] {
            assert_eq!(recognise(&parts(path)), Some((format, scope)), "{path}");
        }
        for path in [
            "agents.md",
            "docs/SKILL.md",
            ".skills/README.md",
            ".skills/a/b/SKILL.md",
            ".claude/settings.json",
            ".claude/commands/x.md",
            "agents/review.md",
        ] {
            assert_eq!(recognise(&parts(path)), None, "{path}");
        }
    }

    #[test]
    fn a_standard_skill_is_read() {
        let text = "---\nname: pdf\ndescription: >\n  Fill forms.\n  Merge files.\nlicense: MIT\nmetadata:\n  author: me\nallowed-tools: Bash(git push *) Read\n---\n# PDF\n";
        let m = read_metadata(GuidanceFormat::RepositorySkill, text, true, "pdf");
        assert_eq!(m.name.as_deref(), Some("pdf"));
        assert_eq!(m.description, "Fill forms. Merge files.");
        assert_eq!(m.tools, ["Bash(git push *)", "Read"]);
        assert_eq!(m.fields[3].value, "1 entries");
        assert_eq!(m.findings, []);
    }

    #[test]
    fn departures_from_the_format_are_named() {
        let of = |text: &str| read_metadata(GuidanceFormat::RepositorySkill, text, true, "pdf");
        for (text, level, says) in [
            ("# PDF\nMerges files.\n", FindingLevel::Error, "no metadata"),
            ("---\nname: pdf\n", FindingLevel::Error, "not closed"),
            (
                "---\nname: PDF\ndescription: x\n---\n",
                FindingLevel::Warning,
                "lowercase",
            ),
            (
                "---\nname: other\ndescription: x\n---\n",
                FindingLevel::Warning,
                "its folder",
            ),
            (
                "---\nname: pdf\n---\nMerges.\n",
                FindingLevel::Warning,
                "no `description`",
            ),
            (
                "---\nname: pdf\ndescription: x\nhooks: y\n---\n",
                FindingLevel::Note,
                "`hooks` is not a field",
            ),
            ("---\nname: [a\n---\n", FindingLevel::Error, "metadata:"),
            ("---\n- a\n- b\n---\n", FindingLevel::Error, "`name: value`"),
        ] {
            let m = of(text);
            assert_eq!(levels(&m), Some(level), "{text}: {:?}", m.findings);
            assert!(
                m.findings.iter().any(|f| f.text.contains(says)),
                "{text}: {:?}",
                m.findings
            );
        }
        assert_eq!(
            of("---\nname: pdf\n---\n# T\nMerges.\n").description,
            "Merges."
        );
        let cut = read_metadata(GuidanceFormat::ClaudeSkill, "---\nname: a\n", false, "a");
        assert!(cut.findings[0].text.contains("larger than 16 KiB"));
    }

    #[test]
    fn an_agent_definition_lists_what_it_asks_for_and_what_is_not_used() {
        let text = "---\nname: reviewer\ndescription: Reviews.\ntools: Read, Grep, Bash(git diff *)\ndisallowedTools: [Write]\nmodel: opus\nskills:\n  - testing\npermissionMode: bypassPermissions\nhooks:\n  PreToolUse: []\nmcpServers: [slack]\nshiny: 1\n---\nBe strict.\n";
        let m = read_metadata(GuidanceFormat::ClaudeAgent, text, true, "reviewer");
        assert_eq!(m.tools, ["Read", "Grep", "Bash(git diff *)", "Write"]);
        assert_eq!(m.skills, ["testing"]);
        assert_eq!(m.model.as_deref(), Some("opus"));
        let used = |name: &str| m.fields.iter().find(|f| f.name == name).unwrap().usage;
        for name in ["permissionMode", "hooks", "mcpServers"] {
            assert_eq!(used(name), FieldUse::NotUsed, "{name}");
        }
        assert_eq!(used("shiny"), FieldUse::Unknown);
        let none = read_metadata(
            GuidanceFormat::ClaudeAgent,
            "---\ndescription: x\n---\n",
            true,
            "notes",
        );
        assert_eq!(levels(&none), Some(FindingLevel::Error));
    }

    #[test]
    fn tags_and_aliases_are_not_read() {
        let text = "---\nname: &n pdf\ndescription: *n\nlicense: !!python/object x\n---\n";
        let m = read_metadata(GuidanceFormat::RepositorySkill, text, true, "pdf");
        let said = m
            .findings
            .iter()
            .filter(|f| f.text.contains("alias"))
            .count();
        assert_eq!(said, 2, "{:?}", m.findings);
        assert!(m.description.is_empty());
    }

    #[test]
    fn what_other_clients_would_run_is_named_and_left_as_text() {
        let body = "Run !`git status` for $ARGUMENTS.\n";
        assert_eq!(read_body(GuidanceFormat::ClaudeSkill, body).len(), 2);
        assert_eq!(read_body(GuidanceFormat::RepositorySkill, body), []);
        assert_eq!(
            read_body(GuidanceFormat::ClaudeMd, "See @docs/rules.md\n").len(),
            1
        );
        for text in ["Mail me@example.com\n", "```\n@a/b\n```\nText\n"] {
            assert_eq!(read_body(GuidanceFormat::ClaudeMd, text), [], "{text}");
        }
    }

    #[test]
    fn hostile_text_stays_bounded() {
        let long = format!("---\nname: a\ndescription: {}\n---\n", "é".repeat(7_000));
        let m = read_metadata(GuidanceFormat::RepositorySkill, &long, true, "a");
        assert!(m.description.len() <= MAX_DESCRIPTION_BYTES);
        let many: String = (0..500).map(|i| format!("f{i}: 1\n")).collect();
        let m = read_metadata(
            GuidanceFormat::RepositorySkill,
            &format!("---\n{many}---\n"),
            true,
            "a",
        );
        assert!(m.fields.len() <= MAX_LIST);
        assert_eq!(one_line("a\u{1b}[31m\n\n b", 10), "a [31m b");
    }
}
