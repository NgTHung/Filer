---
id: "REL-018"
title: "Correlate watch refreshes and release closed views"
status: In Progress
priority: "Medium"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
depends_on: ["core:REL-009"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["bug", "navigation", "cancellation", "ready-for-agent"]
last_updated: 2026-12-05
---

## Summary

Clients need to route automatic directory refreshes to the correct view and release state and pending reads when a view closes. A named inspector also needs to replace obsolete metadata work while ordinary metadata requests stay independent. Simplify view routing shared by the read actors.

## Acceptance Criteria

- [ ] Two views displaying the same Location receive watch refreshes identifiable by view and originating navigation request, after any pending foreground page.
- [ ] Closing a view releases its navigation state and cancels its pending reads. Other views and accepted file operations continue.
- [ ] Scoped metadata requests replace earlier loads of the same kind and view. Unscoped metadata, previews, and valid continuations retain independent lifetimes.
- [ ] Actor commands carry view identity directly. Scanner dispatch groups its inputs and search dispatch accepts only used inputs.
- [ ] Public regressions, API documentation, cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core cover the revised contracts.
