---
id: "TUI-008"
title: "Refresh, sort, and filter the terminal listing"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-004"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "pipeline", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-12-04"
---

## Summary

The listing can go stale as files change. Users also need to change the sort order or show hidden files while browsing. Add manual refresh and listing controls through core. Reuse cursor restoration from folder navigation so these actions preserve the user's place.

## Acceptance Criteria

- [ ] Manual refresh sends public Refresh. Sort and hidden-file controls update the core pipeline and refresh the current folder. Continuation requests use the same pipeline as the first page.
- [ ] Refresh and pipeline changes restore the cursor by Location when the entry survives. When the entry disappears, move to a surviving neighbor or show the empty state. Ordinary movement uses row indexes.
- [ ] Public-core integration tests cover refresh, sort and hidden-file changes, continuation with the new pipeline, and cursor fallback after an entry disappears. Synchronize on events and verify that focused crate checks pass.
