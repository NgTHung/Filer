---
id: "TUI-007"
title: "Add restrained feedback effects with TachyonFX"
status: "To Do"
priority: "Medium"
type: "Feature"
parent: "tui:TUI-001"
milestone: "0.3.1"
depends_on: ["tui:TUI-009", "tui:TUI-010"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cli", "performance", "validation", "enhancement", "ready-for-agent"]
last_updated: "2026-12-04"
---

## Summary

Navigation and loading feel abrupt in a plain terminal list, but effects must never slow browsing. Add bounded feedback effects with [TachyonFX](https://github.com/ratatui/tachyonfx) once one-pane browsing works. Effects operate on rendered output only and never become a prerequisite for data or input transitions.

## Acceptance Criteria

- [ ] TachyonFX supplies bounded feedback effects confined to terminal presentation, with a documented option that disables them.
- [ ] A controllable clock proves input and core results are processed while effects run, and navigation or resize cancels obsolete effects.
- [ ] Idle rendering waits for input, core events, or active effect deadlines instead of drawing on a fixed frame rate.
- [ ] Test-backend checks show identical effects-disabled output, and focused crate checks and tests pass.
