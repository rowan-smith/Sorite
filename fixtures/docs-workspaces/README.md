# Documentation example workspaces

Small, realistic projects that the documentation's screenshots are taken
from (`apps/desktop/src/docs_screenshots.rs`). The generator copies a
workspace to a temporary folder before opening it, so nothing here changes.

Each workspace has something to show on purpose: a compiler warning, one
failing test and a line worth a breakpoint. Keep them small; a screenshot
should not need scrolling.

All of them model the same small shop (prices in cents, 20% VAT, a basket
total and a percentage discount), so pages can compare languages directly:

| Workspace | Build and test | Warning on purpose | Failing test |
|---|---|---|---|
| `rust` | Cargo | unused `rounding` in `discounted` | `a_discount_rounds_down` |
| `dotnet` | `Shop.sln`, xUnit | CS0219 unused `rounding` | `ADiscountRoundsDown` |
| `python` | pytest | `label` adds `str` and `int` (type checker) | `test_a_discount_rounds_down` |
| `java` | Maven, JUnit 5 | unused `rounding` | `aDiscountRoundsDown` |
| `typescript` | `tsc`, Vitest (`npm install` first) | unused `rounding` | `a discount rounds down` |
| `cpp` | CMake, CTest | `-Wunused-variable` on `rounding` | `a_discount_rounds_down` |
| `sql` | (analyser only) | unterminated string in `recent_orders.sql` | — |

`architecture` is a Cargo workspace of seven layers of the same shop with
boundary rules in `.sorite/architecture.toml`; `web` uses `storage`, which
the rules forbid (the Architecture guide).

`extension` is the example of the extension authoring guide: one
`extension.toml` and a sample file. `crates/ide-core/tests/extension_packages.rs`
packs and installs it. `icon-pack` is the example of its icon pack section,
tested in `crates/ide-core/tests/icon_packs.rs` and in the native window.
`team-desk` is the example of its views, tabs and status items, tested in
`crates/ide-core/tests/extension_surfaces.rs` and in the native window.

`agent-files` is a folder with files for AI tools (instructions, skills, an
agent definition and an `.mcp.json`), one of them incomplete on purpose. They
are examples to look at, not instructions for this repository.

The breakpoint line is the call to the VAT function inside the basket total.
The mixed workspace is not stored separately: the generator puts `rust`,
`python` and `sql` side by side in one folder.
