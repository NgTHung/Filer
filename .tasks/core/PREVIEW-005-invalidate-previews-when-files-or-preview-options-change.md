---
id: "PREVIEW-005"
title: "Invalidate previews when files or preview options change"
status: "To Do"
priority: "Medium"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY"]
risk: "Medium"
tags: ["preview", "cache", "bug", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

PreviewCache keys entries by path alone and keeps them for five minutes. On 2026-12-05 a three-byte text preview was returned for a request with max_bytes 64, and returned again after the file was rewritten. Nothing invalidates a preview when a file operation or watcher change touches the file. Key entries by the options that shape the payload, validate them against file identity such as size and modification time, and invalidate them on known changes. CORE-046 owns cache admission limits.

## Acceptance Criteria

- [ ] A request whose PreviewOptions change the payload does not reuse a preview generated under different options.
- [ ] A preview of a file rewritten after caching is regenerated, whether the change came from a Core operation, a watcher event, or an outside writer detected by size or modification time.
- [ ] Unchanged files with equal options still hit the cache, covered by a test.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
