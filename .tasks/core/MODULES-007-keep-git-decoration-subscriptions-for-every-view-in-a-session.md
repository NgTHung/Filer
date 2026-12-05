---
id: "MODULES-007"
title: "Keep Git decoration subscriptions for every view in a Session"
status: "To Do"
priority: "Medium"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
depends_on: ["core:REL-009"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY"]
risk: "Medium"
tags: ["git", "decorations", "bug", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

GitDecorationsActor stores one subscription per Session and removes it before recording each new status result. When a column client requests status for a second directory, the first directory stops receiving decoration invalidations. Key subscriptions by Session and the view identity from REL-009 so each decorated view keeps its watches until it is replaced or the Session closes.

## Acceptance Criteria

- [ ] Status results for two views in one Session keep both subscriptions, and a repository change invalidates each affected view.
- [ ] A newer status for the same view replaces that view's subscription and releases watches no other subscription uses.
- [ ] Session closure removes every subscription for the Session and releases unshared watches.
- [ ] Tests use the existing Git backend and watch fakes with event barriers rather than sleeps.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
