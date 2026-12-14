---
id: "REL-016"
title: "Close superseded and cancelled reads with a correlated terminal result"
status: In Progress
priority: "High"
type: "Bug"
parent: "core:CORE-027"
milestone: "0.3.1"
depends_on: ["core:REL-009"]
rules: ["CORE-LIBRARY", "SESSION-BOUNDARY", "ACTOR-LONG-WORK"]
risk: "Medium"
tags: ["cancellation", "events", "bug", "ready-for-agent"]
whitepaper: "docs/adr/0001-core-runtime-lifecycle.md"
last_updated: 2026-12-14
---

## Summary

A read that Core supersedes or cancels emits nothing, so a client cannot tell a pending request from a dropped one. A 2026-12-05 probe scanned /a and then /b in one Session; request /a received no DirectoryLoaded and no Error. Mutations already end with OperationComplete or a correlated Error. Give every accepted scan, preview, metadata, search, and Git status request exactly one terminal result, using a correlated Error with code Cancelled for superseded and cancelled work, and emit it from the shared read-slot module that REL-009 introduces.

## Acceptance Criteria

- [ ] Every accepted scan, preview, metadata, extended-metadata, search, and Git status request ends with exactly one correlated terminal event: its result, an Error, or a Cancelled Error.
- [ ] Superseded, explicitly cancelled, and Session-closed reads emit a Cancelled Error carrying their Request identity, and no result event follows it.
- [ ] The terminal Cancelled event is emitted from the shared read-slot module rather than repeated in each actor.
- [ ] Public-interface tests use provider barriers to cover supersession, explicit cancel, Session close, and a result that races cancellation.
- [ ] docs/core-api.md states the terminal guarantee for reads beside the existing mutation guarantee.
- [ ] cargo fmt --check, cargo check -p filer-core, and cargo test -p filer-core pass.
