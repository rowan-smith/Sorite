---
name: unit-testing
description: Verify isolated behaviour, invariants and error handling.
---
# unit testing

- Test public behaviour and meaningful invariants rather than implementation details. Use the existing test framework; prefer standard Rust tests for Rust code.
- Keep tests deterministic, independent and fast. Use minimal fixtures and injected clocks or dependencies only where necessary; avoid network, sleeps and shared mutable globals.
- Cover normal, boundary and error cases. For text editing include Unicode, line endings, offsets, empty documents and undo/redo where relevant.
- For bugs, reproduce the failure before the fix when practical. Assert exact expected behaviour and avoid tautological or excessively mocked tests.
- Run the relevant unit suite; report exact commands and failures. Include fast tests in branch CI.
