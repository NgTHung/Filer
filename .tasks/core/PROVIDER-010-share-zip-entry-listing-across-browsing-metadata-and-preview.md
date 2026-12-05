---
id: "PROVIDER-010"
title: "Share ZIP entry listing across browsing, metadata, and preview"
status: "To Do"
priority: "Medium"
type: "Refactor"
milestone: "0.5.0"
rules: ["PROVIDER-ACCESS", "ACTOR-LONG-WORK"]
risk: "Medium"
impact: "Reduces ZIP listing latency and gives the three callers one archive entry interface."
tags: ["archive", "provider", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

ZIP browsing, metadata, and preview each interpret ZIP entries separately. Route them through one internal interface over a seekable reader and use central-directory metadata to avoid opening a payload for each row. Keep ArchiveFs responsible for projecting entries into browsable Locations. Use the [archive benchmark and design notes](../../docs/reviews/2026-12-05-archive-dependencies.md) as the performance and dependency baseline. See core:VFS-004 for empty-directory behavior and core:PIPELINE-013 for archive paging.

## Acceptance Criteria

- [ ] Browsing, metadata, and preview use the same ZIP listing implementation. A Provider-supplied seekable reader works without requiring a local path.
- [ ] Real ZIP fixtures verify entry names, sizes, directory flags, preview totals and truncation, and archive Location identity. Include ZIP64, filename decoding, duplicate names, malformed headers, and Zstandard-compressed entries.
- [ ] A same-host before-and-after run on the 100,000-entry ZIP fixture shows lower median latency for the first 64 preview rows and the full listing. Record peak memory and the resolved package count for default and RAR-enabled builds.
- [ ] Focused archive tests and the filer-core test suite pass. Builds pass with defaults, with archive metadata disabled, and with optional RAR enabled.
