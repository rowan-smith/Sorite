---
title: SQL
---

# SQL

Sorite checks `.sql` files and opens saved execution plans. It does not connect to databases yet.

## What works

- **Editing help without a database:** lexical diagnostics (unterminated strings and comments, unbalanced brackets), an outline of statements, folding, keyword completion and formatting that is checked not to change the statement's tokens.
- **Saved plans:** open a PostgreSQL `EXPLAIN (FORMAT JSON)` file or a SQL Server `.sqlplan` to see the operator tree with the plan's own costs and row counts.

![Keyword completion in a SQL file: "order", a keyword of the generic SQL dialect.](/img/docs/languages/sql/completion-dark.png)

![An unclosed string in a SQL file reported in Problems as "Lexical: This string is never closed" at line 6.](/img/docs/languages/sql/problems-dark.png)

![A saved PostgreSQL execution plan inspected read-only: a summary of operators and times, and the plan tree with costs, estimated and actual rows.](/img/docs/languages/sql/plan-dark.png)

## Not available yet

:::info[Planned]

Database connections, schema introspection, schema-aware completion, running queries, cancelling them, result grids and live plans are planned in Phase 4 (P4-028, P4-029). Nothing in Sorite connects to a database today.

:::

The analyser is a lexer, not a parser: it does not report syntax errors that need the grammar of a particular database.

Detail: [Language analysers](../architecture/language-analysers.md).
