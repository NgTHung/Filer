---
id: "PIPELINE-012"
title: "Keep directory paging cursors valid across other listings in one Session"
status: "To Do"
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY"]
risk: "Medium"
tags: ["paging", "pipeline", "bug", "ready-for-agent"]
last_updated: "2026-12-05"
---

## Summary

PagingSessions::load_provider and load_cached clear every chain the Session owns whenever a request has no cursor, and cache invalidation before a refresh does the same. A 2026-12-05 probe loaded page 1 of A, then page 1 of B, with the same owner; continuing A returned Expired directory paging cursor. A column client therefore loses the parent listing's continuation when it lists a child directory. Release only the chains a new request replaces, and keep the existing capacity and retained-row bounds as the memory limit.

## Acceptance Criteria

- [ ] A first page or refresh of one directory does not expire continuation cursors for another directory in the same Session; a regression of the 2026-12-05 probe fails before the change.
- [ ] A first page or refresh of the same directory still releases that directory's previous chain and its provider handle or retained rows.
- [ ] CancelScan and Session closure still release every chain the Session owns.
- [ ] The 256-chain capacity and retained-row budget still bound total paging state, covered by the existing eviction tests.
- [ ] docs/core-api.md lists every reason a cursor expires.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
