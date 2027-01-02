# 0073: Editor decoration providers and nesting colour roles

- Status: Accepted by the owner on 2026-12-11 with the clarifications below. Before: Proposed (2026-12-11). Contract, roles, cache and crate implemented in EM-005A, the two extensions in EM-005B (2026-12-12), the lexical correctness amendment at the EM-006 review (2026-12-12); see "Implementation notes" and "Owner review at EM-006".
- Date: 2026-12-11
- Builds on [0033](./0033-capability-and-command-contracts.md), [0051](./0051-contribution-registries.md), [0052](./0052-core-invalidation-events.md), [0071](./0071-first-party-functionality-as-bundled-extensions.md) and [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md), and on ADR 0065 (appearance packs, accepted); plan: [Extension management, amendment after NF-013](../roadmap/extension-management.md#amendment-after-nf-013)

## Context

After NF-013 the owner asked for rainbow brackets to become the bundled extension `sorite.rainbow-brackets`, and for a new bundled extension `sorite.rainbow-indents`. Both must use the existing registry, lifecycle and configuration, shared decoration contracts and theme colour roles, release their caches when disabled and do no work while disabled. If no suitable decoration contract exists, the minimum reusable one is to be scheduled.

Today:

- The decoration contract `sorite.decorations` 1 covers **pattern decorations only**: a manifest regular expression painted as a background in one of four styles (`ide-core/src/decorations.rs`). The core's `DecorationProvider` trait computes visible-line decorations, but a manifest cannot bind a compiled-in provider to it, and it has no foreground colour, no guide decoration and no colour role.
- Rainbow brackets are computed **twice, in the frontends**: `ide-workbench` `rainbow_spans` (native) and `src/editor/guides.ts` (WebView), both gated by the core setting `editor.rainbow_brackets`, with six hard-coded tones.
- Indentation guides are drawn by the frontends from `Ide::indent_unit_of` and the setting `editor.indent_guides`, in one colour.

So the gap is a contract: a first-party provider cannot contribute computed decorations through the registry, and decorations cannot name theme roles.

## Decision

1. **`sorite.decorations` version 2** (additive; version 1 pattern providers keep working):
   - A manifest may bind a **compiled-in decoration provider** with `contributes.capabilities` (`contract = "sorite.decorations"`, `version = 2`, `provider = "<extension>/<name>"`), exactly as language providers are bound. The provider is code compiled into Sorite; the manifest runs nothing.
   - Two decoration kinds are added: **`Foreground(role)`** for a character range and **`Guide { column, level, role, active }`** for an indentation guide segment on a line.
   - Colours are **theme roles**, never literal colours. New role sequences `editor.bracketNesting.1` to `.6` and `editor.indentNesting.1` to `.6`, defined by every bundled theme, with fallbacks; users override them through appearance settings (ADR 0065 layering). High-contrast themes define them explicitly.
2. **Visible-range, incremental and bounded.** Providers are asked for the visible lines only. The core decorations subsystem keeps a per-provider cache keyed by document revision, with bounded checkpoints (for example nesting depth every 256 lines) so a scroll or an edit recomputes from the nearest valid checkpoint instead of scanning the document. Where neither a valid checkpoint nor syntax nesting gives the correct depth, the affected colouring is omitted until it can be resolved, never guessed from a bounded lookback. Caps per provider stay as in version 1.
3. **Lifecycle.** A provider exists only while its extension is active. Deactivation (ADR 0072) unregisters it, drops its cache and marks one decorations invalidation; a late result from an older generation is discarded.
4. **Frontends render, never compute.** Both frontends draw the core's decorations; the frontend copies of the rainbow algorithm are retired (a frozen WebView copy only as a documented transitional exception). Ordinary indentation guides stay a core editor feature drawn as today; when `sorite.rainbow-indents` is active its guide decorations replace their colour.
5. **Where the code lives.** The two first-party providers live in one small safe crate, `ide-editor-decorations`, compiled in by a Cargo feature like the language ecosystem crates (ADR 0042), depending only on `ide-text`, `ide-contracts` and the syntax spans the core passes in. No new dependency.
6. **Category.** The standard vocabulary (ADR 0070) gains `editor` for editor enhancements; both extensions use category `editor` and tags `editor` and `appearance`. "Bundled" is shown from provenance, not as a tag.

## Alternatives considered

- **Keep rainbow logic in each frontend behind the extension's enabled flag.** No contract change, but two implementations, no shared caches, and a third party could never provide one.
- **A dedicated "rainbow" contribution point.** Too narrow; version 2 also serves other computed decorations (for example semantic occurrence highlights, Phase 4 inspections).
- **Literal colours in the manifest.** Breaks theme changes and accessibility.

## Consequences

- One reusable contract for computed editor decorations; no new extension mechanism.
- `editor.rainbow_brackets` initialises the extension's enablement only when no explicit extension preference exists (true: enabled; absent or false: disabled, the default); it stays readable as a deprecated alias and is never written again.
- Themes gain twelve role keys.

## Validation

EM-005A (contract, roles, cache, crate), EM-005B (the two extensions, migration, native rendering), with "disabled is dead" tests and the measurements of ADR 0072.

## Owner decisions (2026-12-11)

Accepted by the owner on 2026-12-11 with packages EM-005A, EM-005B and EM-005C, subject to these clarifications, which bind those packages.

**Defaults and ownership.** Rainbow Brackets and Rainbow Indents are bundled extensions, **disabled by default**, independently enableable and disableable, with no dependency on each other. Existing Rainbow Brackets preferences are preserved through migration. Ordinary indentation guides, bracket matching, folding, the minimap and other foundational editor functionality stay core settings. Markdown preview is a bundled extension, **enabled by default**; future spell checking is an independently manageable bundled extension. VCS change markers stay provider-neutral core functionality, not a Git feature.

1. **Decoration correctness.** A bounded lookback must never silently produce a wrong nesting depth. Depth comes from valid incremental checkpoints or from available syntax information (the syntax tree's nesting). Where correct context is not available yet, the affected colouring is **omitted** (the text keeps its base style) until it can be resolved; it is never guessed. Tests cover large documents, deep nesting, multi-line strings and comments, mixed indentation, edits before the viewport and rapid scrolling.
2. **One implementation.** The Rust providers are authoritative; frontends render their results and never compute them. If the frozen WebView keeps its TypeScript rainbow code, that is a documented transitional exception, not maintained or extended, and removed with the WebView workbench's disposition (NF-028). There are no two long-term decoration architectures.
3. **Settings migration.** A legacy `editor.rainbow_brackets` value initialises the extension's enablement only when no explicit preference for `sorite.rainbow-brackets` exists. Migration is idempotent and never overrides a later user choice.
4. **VCS package boundaries.** EM-005C proves provider-neutral markers and removal of a synthetic provider's markers without Git. The regression test for disabling the real Git extension belongs to EM-009 and the Stage B checkpoint (EM-013); the Git migration is not brought into Stage A.
5. **Appearance.** Both extensions use theme-defined nesting colour roles, honour user colour overrides and high-contrast themes, and follow ADR 0065 layering. Disabling either restores ordinary editor rendering and releases its exclusively owned runtime resources.
6. **Classification.** The `editor` category is approved for editor enhancements. Categories and tags stay separate from provenance-derived trust.
7. **Performance.** Bounded caches, incremental computation, cancellation, generation checks and zero extension-owned work while disabled remain required. Visible-range decoration time, scrolling latency, editing latency and memory are measured with neither, either and both extensions enabled.

The agreed scheduling and checkpoints stand (Stage A, owner stop at EM-006). No executable runtime is in scope.

## Addition (2026-12-11, with ADR 0074): accepted

To support the guide appearance settings the owner asked for, `Guide` gains `style` (`line` or `band`) and `opacity` (10 to 100 percent), both rendered by the frontends. Rainbow colour sequences are edited as settings bound to the nesting roles (ADR 0074 decision 6), so the colours stay theme-defined by default and user overrides stay in the ADR 0065 appearance layer. Accepted by the owner on 2026-12-11 with ADR 0074.

## Implementation notes (EM-005A, 2026-12-12)

- **The provider contract** is `ide_contracts::decorations` (`ScanProvider`, `ComputedKind`, `RoleRef`, `ScanState` of at most 256 bytes, `Unresolved`). It lives in the shared contract crate so that the provider crate depends only on `ide-contracts`.
- **Text, not syntax spans.** Decision 5 named the syntax spans the core passes in as a provider input. Providers instead scan the text with their own lexical rules (strings and comments). Syntax highlighting is computed for a window around the view and arrives asynchronously, so a checkpoint built on it would not be a pure function of the text, and resuming from it could give a wrong depth. This is put to the owner at EM-006.
- **Checkpoints and omission.** The core subsystem (`ide-core/src/decorations.rs`) checkpoints every 256 lines, scans at most one checkpoint gap plus the visible lines per request, and leaves a provider's decorations out when no checkpoint is near. It fills checkpoints 8 192 lines per owner turn and marks `Invalidation::Decorations { doc }` (vocabulary 1.7) when they can be drawn. The bounds are 128 caches and 4 096 checkpoints each. Work runs on the owner thread in these bounded steps; there is no worker thread.
- **Ownership.** Which extension owns a role sequence is a host table (`ide_contracts::colour_roles`), and a version 2 binding must name a provider of its own extension.
- **High contrast.** No high-contrast colour theme is bundled yet, so "high-contrast themes define the roles explicitly" applies once one exists.

## Implementation notes (EM-005B, 2026-12-12)

- **Brackets** use per-language lexical rules (comments, strings, Rust raw strings, characters and lifetimes) for Rust, C, C++, C#, Java, JavaScript, TypeScript, JSON and Python; other languages are not decorated. Regular expression literals and C++ raw strings were read as code at first; the EM-006 owner amendment below replaced that limit. A closing bracket closes the nearest open bracket of its kind; one with none open is `Error`.
- **Indents** draw guides at the indentation columns of the enclosing lines instead of multiples of an indent unit, so irregular and mixed indentation need no guess; a blank line shows the guides of the line above it.
- **Active scope** is marked by the host for providers that ask (`marks_active`), over scanned lines only, within 512 lines of the caret; caret moves mark `Decorations { doc }` only while such a provider applies.
- **Owner-thread bound.** Filling is capped at about 2 ms a turn as well as 8 192 lines, after a measurement showed 8 192 lines of bracket scanning take about 8 ms.
- **Previews** (`Ide::decoration_preview`) run the compiled-in provider on its fixed sample with the extension's settings, without activating it.

## Owner review at EM-006 (2026-12-12)

The owner approved Stage A on 2026-12-11 (23:34 UTC) with a correctness amendment. Lightweight incremental lexical scanning replaces the syntax spans of decision 5, but an uncertain nesting depth must never be shown as if it were certain.

### What the scanner does now

- **Every reading, never a guess.** Where the text alone does not say which construct follows, the line is scanned each way. In JavaScript and TypeScript, a `/` after `)`, `}`, `++` or `--` may divide or start a regular expression. The scan state holds the set of distinct readings (at most 4), each with its lexical mode and bracket stack. A bracket is coloured only where every reading gives it the same colour. When the readings meet again (same mode and stack), the scan is certain again.
- **Checkpoints stay exact.** A checkpoint holds the whole set of readings, so it is a pure function of the text before it; no uncertain state is ever stored as if it were certain. A line that would need more than 4 readings, or more than 16 forks while scanned, or a state over 256 bytes, is `Unresolved`: nothing after it is drawn until an edit above it.
- **Constructs.** Regular expression literals (with classes and escapes), C++ raw strings (`R"delim(…)delim"` with encoding prefixes and delimiters up to 16 characters, across lines), JavaScript template literals with `${ … }` substitutions holding code (across lines), C++ digit separators, and escaped and doubled quote delimiters.
- **Reuse, no second parser.** The scanner keys its rules by the core's language ids and stays a per-line lexer of comments, strings and brackets. It parses no grammar, never scans the whole document synchronously and adds no dependency.
- **Shared budget.** Checkpoint filling has one budget per owner turn for all providers together: 8 192 lines and about 2 ms, spent across every pending (document, provider) pair. Two providers share the budget; they do not get one each. A visible-line request still scans at most one checkpoint gap plus the window for each provider.

### Tests

- Unit tests in `ide-editor-decorations` cover comments, strings, escaped delimiters, multiline constructs, Rust characters and raw strings, C++ raw strings and digit separators, regular expressions, ambiguous slashes, template substitutions and the state encoding.
- `crates/ide-core/tests/rainbow_lexical.rs` compares what the core draws with a full scan from line 0. It covers windows across checkpoints and far past multiline constructs, edits before the viewport (opening and closing comments, templates and strings), a burst of edits with no turn in between, an undecidable construct omitted for 600 lines and drawn again once an edit settles it, and two providers sharing one fill budget.

### Remaining limitations

- **JSX and TSX are not decorated.** Brackets inside embedded markup cannot be told from text without a parser, so `javascriptreact` and `typescriptreact` are left plain.
- **Some code stays uncoloured.** When two readings of a `/` never meet again (an unterminated regular expression would mean very different code), the rest of the file is left plain until an edit settles it. This is the amendment's rule: omit rather than guess.
- **Lexical rules are per language.** A language without rules here is not decorated. Rules cover Rust, C, C++, C#, Java, JavaScript, TypeScript, JSON, JSONC and Python. A construct the rules do not model is not detected as uncertain, so it can still give a wrong depth after it. Known cases: C# raw strings opened with more than three quotes, and Python 3.12 f-strings that reuse their own quote inside a replacement field. They are recorded for the language owners; the fix is a rule per construct, not a parser.
- **Owner thread.** Filling stays on the owner thread, provisionally approved. It moves off only if measurements justify it.
- **High contrast.** Verification against a high-contrast theme remains outstanding appearance work.

## NF-028: the WebView's copy retired (2026-12-16)

The transitional exception of clarification 2 is closed. The WebView workbench no longer computes bracket nesting: `document_decorations` now carries the core's computed text colours (`DecorationsReply.foreground`: UTF-16 ranges with a `#rrggbbaa` colour the host resolves from the theme's role, or the theme's error colour for an unmatched bracket), and the page draws them over syntax colours, mapped through unconfirmed edits like other provider decorations. The TypeScript algorithm, its colour classes and the `rainbowBrackets` editor setting on the wire are removed. Decorations arrive with the syntax spans for the visible lines, so typing and scrolling never wait for them. Rainbow Indents' guide decorations are not drawn by the WebView yet (it keeps its ordinary guides); that is a stated difference, not a second implementation. Test: `rainbow_brackets_arrive_as_the_cores_text_colours` (WebView host) and the page's `text colours from the core` tests.

## Version 2.1: syntax colours from a lexer (2026-12-25)

P4-035 (decision D-2) colours languages without a grammar through this contract. `ComputedKind::Syntax(SyntaxClass)` is new: text drawn in the theme's syntax colour for a class, under every other decoration. Such a scanner is not bound as a capability. It belongs to a language's analysis provider (`LanguageProvider::highlighter`), so it follows the language's extension without a manifest change, shares the budget of all decorations, and is not listed among optional decorations. The syntax worker runs the same scanner over snippets inside other languages. See [lexical highlighting](../architecture/language-analysers.md#lexical-highlighting).

## Version 3: what belongs to a whole line (2027-01-01) {#version-3}

P4E-048 (Error Lens) needs text after a line, and problems instead of a scan of the text. Version 3 adds this beside versions 1 and 2, which do not change.

- **The provider.** `LineProvider::decorate(cx, facts, out)` gets named facts of the lines on the screen and returns data. A manifest binds it like a version 2 provider, with `version = 3`, and only to its own extension.
- **The facts** are what the core already has: the problems that start on these lines and the caret's line. A provider reads no file, runs nothing and waits for nothing. Later needs (blame, coverage) are new fields here, not new channels.
- **The forms.** `Note` (text after the line, how serious it is, and the place it is about), `Tint` of the line, `Mark` beside its number. Colours are the theme's for error, warning, information and hint; no provider names a colour. Pictures (P4E-041) get their form with the package that needs it; swatches became [a kind of version 2](#swatch).
- **Bounds.** One of each form for a line and provider, at most 400 characters in a note, nothing on lines that were not asked for. Control characters and the marks that reverse the direction of text are taken out, because a message can quote anything.
- **Layout.** A note takes no part in it. It moves no caret, wraps no line, changes no scroll width, is cut at the edge of the view and is left out where about 12 columns are not free. It stands after everything drawn on the line's last row, also in text that runs from right to left.
- **Order.** The debugger's tint and marks win over a provider's.
- **Nothing is kept.** The answer is computed for the lines on the screen and dropped with the frame, so there is nothing to invalidate. Without a bound provider, or without problems in the file, the call returns at once.

Rejected: an inlay at the end of the line, as the debugger's values are drawn. It is part of layout, so a long message would wrap lines and widen the scroll range.

## A sample of a colour (2027-01-01) {#swatch}

P4E-027 (Colour Preview) shows the colours that a text writes. They are found by the version 2 scan, which already knows comments and strings and keeps its place between lines, so the sample is a new kind of that version and not a form of version 3.

- **`ComputedKind::Swatch`** carries the colour in sRGB, how the text writes it, whether sRGB can show it, and where the sample stands (before the text, beside the number, or both). It is the one kind whose colour is the file's and not the theme's.
- **The values are in the contracts crate** (`colour`): reading and writing nine notations, compositing and contrast. The scan, the picker and later extensions (CSS Explorer, Accessibility Lens) use the same code.
- **Bounds** are those of version 2: 256 for a line, no line over 65,536 characters, 2,000 for a request.
- **The sample takes two columns** and is part of layout, as an inlay hint is. The caret, copying and saving know nothing of it.
- **Changing a colour is the workbench's**, not the provider's: a provider returns data. The change names the text it replaces and is refused when that is no longer there.
- **The web's files had no names.** CSS, SCSS, Less, HTML and SVG were plain text to Sorite. A bundled extension with data only, `sorite.web-files`, now names them and their comments. It is no language support: no grammar, no server.

Rejected: asking a CSS language server for its colours. It is exact for variables, but starts a process for something the text alone answers in most places. A server's colours can be added as another source later.

## What a number means (2027-01-01) {#explained}

P4E-040 (Literal Hints) adds one more kind to version 2.

- **`ComputedKind::Explained { meaning, value }`** carries what the number counts (an HTTP status, a point in time, a length of time, bytes) and the number. The words are made by `quantity` in the contracts crate, so the editor, Explain Number and later extensions say the same.
- **No free text in version 2.** A kind stays small, comparable and copyable, and a provider cannot put words of its own into the code. Free text belongs to a note of version 3, after the line.
- **The name decides.** A provider may not conclude a unit from the size of a number. Where the name leaves it open, nothing is drawn and the person can ask.
- **Times are UTC.** The time zone of the machine needs a library or calls of the operating system that Sorite does not use; neither was added for this.

## Characters that are not what they seem (2027-01-01) {#suspect}

P4E-050 (Unicode Inspector) adds `ComputedKind::Suspect { character, concern }` to version 2: one character, and what may be wrong with it.

- **One list of hidden characters.** `characters` in the contracts crate says which characters are invisible and which reorder text. Five crates had lists of their own, and they differed; they ask this one now.
- **Facts from Unicode, no new dependency.** Names, scripts, look-alikes and composed forms come from a table of 441 KiB in `ide-text`, made from Unicode's files by `tools/unicode/tables.py`. An answer reads it where it lies; nothing is unpacked.
- **Never a letter only because it is not ASCII.** A look-alike is marked only in a word that also has ASCII letters, and only if every other letter of the word looks like one too.

## The block around the caret (2027-01-01) {#block}

P4E-033 extends Rainbow Indents. The provider, its id and its settings stay; no second guide engine is added.

- **The host asks the parser for the active guide.** `SyntaxTree::block_around` names the block around a line: where it opens, which lines are in it, and the column of its guide. It runs on the syntax worker, only for a provider that marks the active scope, and only when the caret's line or the text changed. The frontend asks (`Ide::request_caret_block`), as it does for folds.
- **Indentation remains the answer without a parser**: no grammar, no answer yet, or no block known. While the number of lines is the same, the last block stays until the next answer, so the guide does not jump with each key.
- **Guides read text and comments with the shared lexer**, the one of Rainbow Brackets. Where it gives up, indentation alone goes on; the guides do not stop, as colours of brackets must, because a guide says where the text stands and not what belongs together.
- **`ComputedKind::MixedIndentation`** is new in version 2: the blanks a line begins with, where their depth depends on the tab size. The host words the hint.
- **The depth of the state** falls from 128 to 127 levels, for two bytes of its own.

## Markers in comments, and their list (2027-01-01) {#markers}

P4E-035 extends TODO Highlights. The id, the command and enablement (on) stay; the manifest's pattern is replaced by a compiled-in provider, `sorite.todo-highlights/markers`.

- **`ComputedKind::Marker`** is new in version 2: how urgent, whether it is known to stand in a comment, and how much of the comment stands before and after it on its line. Frontends choose the colours.
- **`ScanContext.comments`** gives every provider the language's comment marks. The marker provider uses the shared lexer where it reads the language, those marks elsewhere, and in files without comments every place, marked as a guess.
- **The list of the folder asks the same provider**, so the list and the editor cannot disagree. Which files hold a word is asked of Find in Files: its text index, ignore rules, limits and unsaved documents. There is no second scanner, index or watcher.
- **Closed folders are not watched**, as everywhere in Sorite, so that the number of watches does not grow with the workspace. A list that was read is read again when the window gets the focus back, at most every five seconds, and the old one stays until then.
- **Only the shown window reads.** A hidden window costs the set of changed paths it was told about, at most 256.
- **The text index answers a choice.** `TODO|FIXME` used to read every file, because no single piece of text is in all matches. Now each branch is asked for. Find in Files and agents' searches gain the same.
- **The window is the core's**, registered while the extension is on, as the AI workbench's are. A declarative view has no filter, no grouping and no reviewed change; making one that has them was not needed for a single user of it.
- **`insert_comment`** is a new declarative action (manifest format 7): text written as a comment of the document's language.

## Who changed a line last (2027-01-01) {#last-change}

P4E-034 adds Git Lens, `sorite.git-lens/change`, a line provider of contract 3.

- **`Facts.caret_change`** is the last change of the caret's line (`LastChange`: a revision, in no revision yet, or not saved yet), and `Facts.now` the time. Only the caret's line: for all of them there is the column of line annotations.
- **`LineProvider::reads_changes`** says that a provider needs it. Only then does the host ask version control, so a window without such an extension starts nothing for it.
- **`About`** replaces the place a note was about: a problem, whose fixes open, or the change of the line, whose popup opens. The provider names what it is about; the frontend decides what choosing it does.
- **One owner of annotations.** The column and the note share the core's annotation of a document, its limits and its lane. The note's is wanted for the document with the focus alone, after it has had it for 0.4 s.
- **A cut-off history names no one.** In a shallow copy Git gives every older line to the oldest commit there is, in the same words as a first commit's own. `AnnotatedRevision::cut_off` (version control contract 1.3) tells the two apart, and the note then says "or earlier" instead of a name.
- **The provider is asked about the file on disk, not about the editor's text.** Its answer stands until the file or the repository changes. An edit compares the editor's text with the file, without a program. Before, each pause in typing started one, for the column too.

## Requirements in manifests (2027-01-01) {#requirements}

P4E-041 adds Dependency Version Lens, `sorite.dependency-version-lens/versions`, a line provider of contract 3.

- **`Facts.requirements`** has each requirement on the lines asked for: what is written, the versions of the project's graph, and what the last answers of the package manager said. `LineProvider::reads_requirements` says that a provider needs them; only then is a manifest's project read.
- **One reader.** They come from the graph of the Dependencies window ([ADR 0085](./0085-dependency-graphs.md)), which already knew where each requirement is written. There is no second parser of manifests and no comparison of versions: each ecosystem orders them in its own way, so what is newer is only what its package manager named.
- **No question by itself.** The host keeps the last answer for outdated packages and the last audit of each project in memory, with their time. An answer counts for a requirement only while the version it was about is the one in use.
- **Names.** Provider contract 3.59 has a language provider say what its package manager calls a package (`managed_name`: Maven's coordinates) and when two names mean one (`same_package`: Python and NuGet). The Dependencies window uses it for changes as well; before, it asked Maven projects for a change by the artifact's name alone, which was refused.
- **Edits.** The graph keeps the line each requirement was read from. While the file is edited, a requirement is where the same line stands now; a changed line has none until it is saved.
- **Off** drops what was read for it, unless the Dependencies window asked too.

## Pictures in the text (2027-01-01) {#pictures}

P4E-032 adds Icon Preview, `sorite.icon-preview/pictures`, a scan provider.

- **`ComputedKind::Picture`** says that the characters name an SVG file (`PictureSource::File`) or begin an `<svg>` element (`Markup`), and where the drawing goes. It has no bytes and no path: a provider reads no files, so it cannot know whether the file is there. Where it is not, nothing is drawn. `ScanProvider::reads_pictures` says that a provider can give them; without such a provider the host keeps nothing.
- **The host decides which file a name means**, reads it on the background lanes, and never outside the folder that is open. Links are followed first and the result is checked.
- **One renderer.** Files and elements go through the checked renderer of icon packs ([ADR 0065](./0065-appearance-packs-and-semantic-icons.md)): no scripts, style sheets, pictures, links outside the document or document types, with its limits on size, elements and work. An element of a page is first written as a document: names as JSX writes them, listeners and classes left out. What a program decides is never guessed.
- **One cache of drawings**, shared with icon packs, and bounds for what is known: 256 pictures, 4 MiB, 32 watched folders. Only what the window draws is asked for.
- **Colour.** A drawing that is all black, or takes `currentColor`, is drawn in the colour of the text, which is readable in every theme.
- **Drawn by the host over room left in the line.** The editor view has no new kind of picture; the room is an inlay of three columns.

## Coverage at each line (2027-01-02) {#coverage}

P4E-049 adds Coverage Lens, `sorite.coverage-lens/lines`, a line provider of contract 3.

- **`Facts.coverage`** has, for each measured line asked for, whether it ran, in part or not, its count and branches where the tool gave them, how many tests are known to have run it, what the result chosen for comparison says, and whether the line may be another one. `LineProvider::reads_coverage` says that a provider needs them; only then does the host follow the lines of open files.
- **The host works them out once for each edit**, not once for each drawing.
- **`Tone::Success`** is new, for what is as it should be. `About::Coverage` has a press on the note open the details.
