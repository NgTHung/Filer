---
id: "API-022"
title: "Migrate callers to the LocationRef constructors"
status: In Progress
priority: "Low"
type: "Refactor"
milestone: "0.3.1"
depends_on: ["core:API-021"]
risk: "Low"
impact: "Updates Location reference construction across Core and its examples without changing identity or routing."
tags: ["api", "location", "refactor", "ready-for-agent"]
last_updated: 2026-11-29
---

## Summary

Constructing a local Location only to borrow it for a LocationRef clones the descriptor and repeats the same conversion at each call site. Use LocationRef::local for local paths and the From implementation for existing Locations.

## Acceptance Criteria

- [ ] Core sources, tests, examples, benchmarks, and documentation use LocationRef::local for direct local paths and LocationRef::from for existing Locations.
- [ ] Provider-specific and segmented references retain their descriptors and identities. The public from_location method remains available and its equivalence tests pass.
- [ ] Formatting, Clippy, the Core test suite, and checks for all Core targets and the standalone benchmark adapter pass.
