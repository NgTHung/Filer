---
id: "TUI-010"
title: "Refresh the terminal listing after external changes"
status: "To Do"
priority: "High"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-008"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "watcher", "testing", "enhancement", "ready-for-agent"]
last_updated: "2026-12-04"
---

## Summary

Changes made outside the terminal can leave the current folder listing out of date. Watch the active folder through core and route change notifications through the manual refresh path.

## Acceptance Criteria

- [ ] An external change to the active folder triggers a refresh through public core commands. Late notifications for folders already left cannot refresh or replace the active listing.
- [ ] The core bridge continues receiving events during listing loads, recoverable errors, and read-only shutdown.
- [ ] Public-core integration tests cover external changes, events from a folder already left, error recovery, and orderly shutdown. Synchronize on events or barriers and verify that focused crate checks pass.
