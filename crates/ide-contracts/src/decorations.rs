//! `sorite.decorations` versions 2 and 3 (ADR 0073): computed editor
//! decorations from compiled-in providers.
//!
//! A provider is a line scanner. The host keeps the scan state at
//! checkpoints, so decorating the visible lines starts from the nearest
//! valid checkpoint instead of the top of the document; where no valid
//! checkpoint is near enough, the host leaves the colouring out until
//! later turns have filled the checkpoints, and never guesses a state.
//! A provider only computes: colours are theme roles ([`RoleRef`]),
//! frontends draw the result, and nothing here runs extension code.
//!
//! Minor version 1 added lexical highlighting ([`ComputedKind::Syntax`]):
//! a language without a grammar colours its text from its lexer, in the
//! theme's syntax colours.
//!
//! Version 3 adds line decorations ([`LineProvider`]): a note after the
//! end of a line, a tint of the whole line and a mark beside its number,
//! computed from facts the host already has ([`Facts`]) and not from a scan
//! of the text. They take part in no layout: a note never moves the caret,
//! wraps a line or covers its text.
//!
//! Version 1 (pattern decorations from the manifest) is unchanged.

use std::ops::Range;

use crate::colour_roles;

/// The decoration contract version this build implements.
pub const DECORATIONS_VERSION: u32 = 3;
/// Most bytes of scan state a provider may keep per checkpoint.
pub const MAX_STATE_BYTES: usize = 256;
/// Most decorations one line may produce.
pub const MAX_PER_LINE: usize = 256;
/// Lines either side of the caret the host follows an active guide run.
pub const ACTIVE_REACH: usize = 512;

/// One colour role of a role sequence: `editor.bracketNesting.3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RoleRef {
    /// The sequence prefix, from [`colour_roles::ROLE_SEQUENCES`].
    pub sequence: &'static str,
    /// 1-based position in the sequence.
    pub index: u8,
}

impl RoleRef {
    /// The role at `level` (0-based nesting level) of `prefix`, cycling
    /// through the sequence; `None` for an unknown sequence.
    pub fn cycling(prefix: &str, level: usize) -> Option<RoleRef> {
        let sequence = colour_roles::sequence(prefix)?;
        let index = u8::try_from(level % sequence.len() + 1).ok()?;
        Some(RoleRef {
            sequence: sequence.prefix,
            index,
        })
    }

    /// `editor.bracketNesting.3`.
    pub fn name(&self) -> String {
        format!("{}.{}", self.sequence, self.index)
    }
}

/// How an indentation guide is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GuideStyle {
    /// A thin vertical line.
    #[default]
    Line,
    /// A band filling the indentation column.
    Band,
}

/// What a piece of text is to a lexer, drawn in the theme's syntax colour
/// for it. A lexer knows words and marks, not meanings: it has no class
/// for a function or a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxClass {
    Comment,
    Keyword,
    /// A word the language reserves for a type.
    Type,
    String,
    /// An escape inside text (`\d`, `\n`).
    Escape,
    Number,
    Operator,
    Punctuation,
    /// Any other name.
    Name,
    /// A placeholder for a value given later (`$1`, `:id`).
    Parameter,
    /// A line for the tool that reads the text, not for the language.
    Directive,
}

/// Where the sample of a colour stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SwatchPlace {
    /// Before the text that writes it.
    #[default]
    Text,
    /// Beside the line number: the first of the line.
    Gutter,
    Both,
}

/// What of a text is a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureSource {
    /// The range is a path as the text writes it.
    File,
    /// The range begins an element `<svg` that the text itself writes.
    Markup,
}

/// How much a marker in a comment asks for attention.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Urgency {
    High,
    #[default]
    Normal,
    Low,
}

/// What a computed decoration draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComputedKind {
    /// Text of the range drawn in the role's colour.
    Foreground(RoleRef),
    /// Text of the range drawn in the theme's error colour, such as an
    /// unmatched bracket.
    Error,
    /// Text of the range drawn in a syntax colour (lexical highlighting),
    /// under every other decoration.
    Syntax(SyntaxClass),
    /// The range writes a colour: a sample of it beside the text, in the
    /// colour itself and not the theme's.
    Swatch {
        /// Red, green, blue and alpha of sRGB.
        colour: [u8; 4],
        /// How the text writes it, so that a change can keep to it.
        notation: crate::colour::Notation,
        /// sRGB cannot show it: `colour` is the nearest.
        clipped: bool,
        place: SwatchPlace,
    },
    /// The range names an SVG file or begins an `<svg>`: the host looks for
    /// it, checks it, and draws it small beside the text. It draws nothing
    /// where there is no such file.
    Picture {
        source: PictureSource,
        place: SwatchPlace,
    },
    /// The range writes a whole number whose unit the code says: what it
    /// means stands after it, as [`Meaning::explain`] words it.
    ///
    /// [`Meaning::explain`]: crate::quantity::Meaning::explain
    Explained {
        meaning: crate::quantity::Meaning,
        /// The number, or what a product of numbers comes to.
        value: i64,
    },
    /// The range is a character that is not what it seems.
    Suspect {
        character: char,
        concern: crate::characters::Concern,
    },
    /// A word left in a comment for later, such as `TODO`, with the name in
    /// brackets after it.
    Marker {
        urgency: Urgency,
        /// It stands in a comment. Else it was found by its letters alone.
        sure: bool,
        /// How many characters of its comment, or else of its line, stand
        /// before and after it on that line.
        before: u32,
        after: u32,
    },
    /// The blanks a line begins with mix tabs and spaces so that how deep it
    /// stands depends on the tab size.
    MixedIndentation,
    /// An indentation guide segment on the range's line.
    Guide {
        /// Display column of the guide (tabs expanded).
        column: u32,
        /// Nesting level, 0 for the outermost.
        level: u16,
        role: RoleRef,
        /// The guide of the scope the caret is in.
        active: bool,
        style: GuideStyle,
        /// 10 to 100 percent.
        opacity: u8,
    },
}

/// One decoration, in chars from the start of the document.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ComputedDecoration {
    pub range: Range<usize>,
    pub kind: ComputedKind,
}

/// A provider's state between lines: opaque bytes, at most
/// [`MAX_STATE_BYTES`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ScanState(Vec<u8>);

impl ScanState {
    /// Bytes past [`MAX_STATE_BYTES`] are refused: the line is unresolved.
    pub fn new(bytes: Vec<u8>) -> Result<ScanState, Unresolved> {
        if bytes.len() > MAX_STATE_BYTES {
            Err(Unresolved)
        } else {
            Ok(ScanState(bytes))
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The provider cannot give a correct state or decorations from here
/// (deeper than it tracks, a state that would not fit): the host omits
/// the affected decorations instead of guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unresolved;

/// A setting value as a provider reads it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingValue {
    Bool(bool),
    Integer(i64),
    Text(String),
    List(Vec<String>),
}

/// The marks a language writes comments with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Comments<'a> {
    /// What begins a comment to the end of the line.
    pub line: Option<&'a str>,
    /// What begins and what ends one over several lines.
    pub block: Option<(&'a str, &'a str)>,
}

/// What a provider knows about the document it scans.
#[derive(Clone, Copy)]
pub struct ScanContext<'a> {
    /// The document's language id.
    pub language: &'a str,
    /// Columns per tab for guide columns.
    pub tab_size: u32,
    /// The language's comment marks, as its definition has them.
    pub comments: Comments<'a>,
    /// The extension's effective settings for this document.
    pub settings: &'a dyn Fn(&str) -> Option<SettingValue>,
}

impl std::fmt::Debug for ScanContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanContext")
            .field("language", &self.language)
            .field("tab_size", &self.tab_size)
            .finish_non_exhaustive()
    }
}

impl ScanContext<'_> {
    pub fn bool(&self, key: &str, default: bool) -> bool {
        match (self.settings)(key) {
            Some(SettingValue::Bool(b)) => b,
            _ => default,
        }
    }

    pub fn integer(&self, key: &str, default: i64) -> i64 {
        match (self.settings)(key) {
            Some(SettingValue::Integer(n)) => n,
            _ => default,
        }
    }

    pub fn text(&self, key: &str) -> Option<String> {
        match (self.settings)(key) {
            Some(SettingValue::Text(t)) => Some(t),
            _ => None,
        }
    }
}

/// One line handed to a provider.
#[derive(Debug, Clone, Copy)]
pub struct Line<'a> {
    /// 0-based line number.
    pub number: usize,
    /// The line's text without its line break.
    pub text: &'a str,
    /// Char offset of the line's start in the document.
    pub start: usize,
}

/// A compiled-in provider of `sorite.decorations` version 2.
///
/// `scan` must be a pure function of the state, the line and the context:
/// the host relies on that to resume from checkpoints and to drop them
/// after an edit.
pub trait ScanProvider: Send + Sync + std::fmt::Debug {
    /// `extension/name`, as manifests bind it.
    fn id(&self) -> &str;

    /// Whether the provider decorates documents of `language`.
    fn applies_to(&self, language: &str) -> bool;

    /// Setting ids whose value changes the scan state (so the host drops
    /// its checkpoints when one changes); other settings change only the
    /// output.
    fn state_settings(&self) -> &[&str] {
        &[]
    }

    /// Whether the host marks the active guide run (ADR 0073 active
    /// scope). The guides a provider emits form vertical runs at one
    /// column; with this on, the host marks the innermost run through the
    /// caret's line as `active`, within [`ACTIVE_REACH`] lines of the
    /// caret, and marks none when the run cannot be followed that far.
    fn marks_active(&self, _cx: &ScanContext) -> bool {
        false
    }

    /// A fixed sample `(language, text)` the host decorates for settings
    /// previews, also while the extension is disabled.
    fn reads_pictures(&self) -> bool {
        false
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        None
    }

    /// The state at the start of the document.
    fn initial(&self, cx: &ScanContext) -> ScanState;

    /// Advance `state` over `line`, pushing at most [`MAX_PER_LINE`]
    /// decorations to `out` when it is given.
    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved>;
}

/// Most characters of a note; the host cuts longer ones.
pub const MAX_NOTE_CHARS: usize = 400;

/// How serious something is, drawn in the theme's colour for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tone {
    Error,
    Warning,
    Information,
    Hint,
    /// Nothing is wrong: what did as it should.
    Success,
}

/// Who changed a line last, as version control says for the text that is
/// open now. It says nothing about who wrote the rest of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastChange<'a> {
    Revision {
        /// Short id for people.
        id: &'a str,
        author: &'a str,
        /// Seconds since the Unix epoch.
        time: i64,
        /// First line of the message.
        subject: &'a str,
        /// The history here begins with it: the line is from this revision
        /// or an earlier one, which may be someone else's.
        cut_off: bool,
    },
    /// Saved, but in no revision yet.
    Uncommitted,
    /// Not saved yet.
    Unsaved,
}

/// A requirement on a package as a manifest writes it, and what is known of
/// it: from the project's files, and from what the person last asked the
/// package manager. Nothing is looked up for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement<'a> {
    /// 0-based line it starts on.
    pub line: usize,
    /// Char offset of its start in the document.
    pub at: usize,
    /// The requirement as written (`^1.2`).
    pub written: Option<&'a str>,
    /// The versions the lockfile, or the tool, chose for it.
    pub versions: &'a [String],
    /// Why no package was found for it.
    pub missing: Option<&'a str>,
    /// The newest version that the requirement allows, and the newest of
    /// all, when the last answer named the package for a version above.
    pub wanted: Option<&'a str>,
    pub latest: Option<&'a str>,
    /// When that was asked, in seconds since the Unix epoch.
    pub asked: i64,
    /// Advisories that the last audit had for a version above, and the
    /// worst of their severities in a word.
    pub advisories: usize,
    pub severity: &'a str,
}

/// What choosing a note does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    /// A problem at this char offset: the caret goes there and its fixes
    /// are offered.
    Problem(usize),
    /// The last change of the line: what is known of it opens.
    Change,
    /// A requirement on a package at this char offset: what is known of it
    /// opens.
    Requirement(usize),
    /// What the tests ran of this line: what is known of it opens.
    Coverage,
}

/// A problem that a language server, compiler or analyser reported for the
/// open document, where it is now. Providers show it; they never judge it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Problem<'a> {
    /// 0-based line it starts on.
    pub line: usize,
    /// Char offset of its start in the document.
    pub at: usize,
    pub tone: Tone,
    /// As reported: possibly several lines, from a program that is not
    /// trusted to format it.
    pub message: &'a str,
    /// Who says so (`rustc`, `ruff`).
    pub source: Option<&'a str>,
    /// Their name for the rule.
    pub code: Option<&'a str>,
}

/// Whether a line ran in the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ran {
    Whole,
    /// It ran, and some of its branches did not.
    InPart,
    Never,
}

/// What a coverage run says of a line that can run. Lines without one say
/// nothing: they cannot run, were not measured, or changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Covered {
    /// 0-based, in the text as it is now.
    pub line: usize,
    pub ran: Ran,
    /// How often, where the tool counts.
    pub hits: Option<u64>,
    /// Branches that ran, and all, where they were measured.
    pub branches: Option<(u32, u32)>,
    /// How it was in the run that it is compared with.
    pub before: Option<Ran>,
    /// How many tests ran it, when the run noted that.
    pub tests: Option<u32>,
    /// The file had changed before the report was read, so this may belong
    /// to another line.
    pub uncertain: bool,
}

/// What the host knows about the lines asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts<'a> {
    /// Problems that start on these lines, in the order of their place.
    pub problems: &'a [Problem<'a>],
    /// The line of the caret, when it is known.
    pub caret_line: Option<usize>,
    /// Who changed that line last, for providers that
    /// [read it](LineProvider::reads_changes), once it is known.
    pub caret_change: Option<LastChange<'a>>,
    /// Requirements on packages that are written on these lines, for
    /// providers that [read them](LineProvider::reads_requirements).
    pub requirements: &'a [Requirement<'a>],
    /// What the tests ran, by line, for providers that
    /// [read it](LineProvider::reads_coverage).
    pub coverage: &'a [Covered],
    /// The time now, in seconds since the Unix epoch.
    pub now: i64,
}

/// What a line decoration draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineForm {
    /// Text after the end of the line, as far as there is room.
    Note {
        text: String,
        tone: Tone,
        about: Option<About>,
    },
    /// The whole line tinted.
    Tint(Tone),
    /// A mark beside the line number.
    Mark(Tone),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDecoration {
    /// 0-based line.
    pub line: usize,
    pub form: LineForm,
}

/// A compiled-in provider of `sorite.decorations` version 3.
///
/// It computes from the facts alone, on the thread that draws: no files, no
/// programs, no waiting. The host keeps one decoration of each form for a
/// line and provider, and only those on lines it asked about.
pub trait LineProvider: Send + Sync + std::fmt::Debug {
    /// `extension/name`, as manifests bind it.
    fn id(&self) -> &str;

    /// Whether it needs [`Facts::caret_change`]. Only then does the host
    /// ask version control, for the document being edited.
    fn reads_changes(&self) -> bool {
        false
    }

    /// Whether it needs [`Facts::requirements`]. Only then does the host
    /// read the dependencies of the project whose manifest is shown.
    fn reads_requirements(&self) -> bool {
        false
    }

    /// Whether it needs [`Facts::coverage`]. Only then does the host work
    /// out where the marks of the document shown are now, and ask coverage
    /// runs to note which test ran each line.
    fn reads_coverage(&self) -> bool {
        false
    }

    /// Decorate the lines of `facts`.
    fn decorate(&self, cx: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_cycle_through_the_sequence() {
        let role = RoleRef::cycling("editor.bracketNesting", 0).unwrap();
        assert_eq!(role.name(), "editor.bracketNesting.1");
        assert_eq!(
            RoleRef::cycling("editor.bracketNesting", 7).unwrap().name(),
            "editor.bracketNesting.2"
        );
        assert!(RoleRef::cycling("safety", 0).is_none());
        assert!(ScanState::new(vec![0; MAX_STATE_BYTES + 1]).is_err());
        assert!(ScanState::new(vec![0; MAX_STATE_BYTES]).is_ok());
    }
}
