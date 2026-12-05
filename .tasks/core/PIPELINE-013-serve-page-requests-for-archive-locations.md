---
id: "PIPELINE-013"
title: "Serve page requests for archive locations"
status: "To Do"
priority: "Medium"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "PIPELINE-TRANSFORMS"]
risk: "Medium"
tags: ["paging", "archive", "bug", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

scan_segmented_location ignores DirectoryLoadMode::Page. On 2026-12-05 a one-row page request for a ZIP member directory returned DirectoryLoaded with all three entries and no cursor, so a paged client waiting for a page event never receives one. Route segmented listings through the shared paging path so archive and direct locations honor the same page contract. VFS-004 owns empty ZIP directories.

## Acceptance Criteria

- [ ] A page request for an archive location emits the same page event, limit, cursor, and completion state as a direct location with the same entries.
- [ ] Continuation cursors for archive locations follow the documented expiry and single-use rules.
- [ ] Snapshot requests for archive locations keep their current behavior.
- [ ] Segmented and direct scans share paging logic instead of a separate archive path.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
