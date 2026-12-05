---
title: Testing
sidebar_position: 1
---

# Testing

Use fast deterministic tests for routine changes, targeted integration tests for subsystem boundaries and a small set of end-to-end tests for important user workflows. Add broader checks as the IDE develops.

Read the [CI strategy](./ci-strategy.md) for when checks run and [performance guidance](../performance.md) for measurement. The repository's testing skills describe implementation-specific workflows.

:::tip

A passing unit suite is not proof that the application launches. Validate critical user workflows through the real application when they exist.

:::
