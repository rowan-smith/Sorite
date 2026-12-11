# 0073: Editor decoration providers and nesting colour roles

- Status: Proposed (2026-12-11), awaiting the owner's review.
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
2. **Visible-range, incremental and bounded.** Providers are asked for the visible lines only. The core decorations subsystem keeps a per-provider cache keyed by document revision, with bounded checkpoints (for example nesting depth every 256 lines) so a scroll or an edit recomputes from the nearest valid checkpoint instead of scanning the document; a bounded lookback (today's 20,000 characters) caps the cost when no checkpoint exists. Caps per provider stay as in version 1.
3. **Lifecycle.** A provider exists only while its extension is active. Deactivation (ADR 0072) unregisters it, drops its cache and marks one decorations invalidation; a late result from an older generation is discarded.
4. **Frontends render, never compute.** Both frontends draw the core's decorations; the frontend copies of the rainbow algorithm are retired. Ordinary indentation guides stay a core editor feature drawn as today; when `sorite.rainbow-indents` is active its guide decorations replace their colour.
5. **Where the code lives.** The two first-party providers live in one small safe crate, `ide-editor-decorations`, compiled in by a Cargo feature like the language ecosystem crates (ADR 0042), depending only on `ide-text`, `ide-contracts` and the syntax spans the core passes in. No new dependency.
6. **Category.** The standard vocabulary (ADR 0070) gains `editor` for editor enhancements; both extensions use category `editor` and tags `editor` and `appearance`. "Bundled" is shown from provenance, not as a tag.

## Alternatives considered

- **Keep rainbow logic in each frontend behind the extension's enabled flag.** No contract change, but two implementations, no shared caches, and a third party could never provide one.
- **A dedicated "rainbow" contribution point.** Too narrow; version 2 also serves other computed decorations (for example semantic occurrence highlights, Phase 4 inspections).
- **Literal colours in the manifest.** Breaks theme changes and accessibility.

## Consequences

- One reusable contract for computed editor decorations; no new extension mechanism.
- `editor.rainbow_brackets` migrates to the extension's enablement (true: enabled; absent or false: disabled, the current default) and stays readable as a deprecated alias; it is never written again.
- Themes gain twelve role keys.

## Validation

EM-005A (contract, roles, cache, crate), EM-005B (the two extensions, migration, native rendering), with "disabled is dead" tests and the measurements of ADR 0072.
