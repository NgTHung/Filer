---
id: "API-022"
title: "Migrate callers to the LocationRef constructors"
status: Done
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

- [x] Core sources, tests, examples, benchmarks, and documentation use LocationRef::local for direct local paths and LocationRef::from for existing Locations.
- [x] Provider-specific and segmented references retain their descriptors and identities. The public from_location method remains available and its equivalence tests pass.
- [x] Formatting, Clippy, the Core test suite, and checks for all Core targets and the standalone benchmark adapter pass.

## Verification

- The caller audit found 263 migrated calls. The compatibility method is exercised by the two constructor equivalence tests.
- `cargo test --locked -p filer-core` passed 969 tests and doctests. The suite marked 22 cases ignored.
- Formatting and all-target checks passed for Core and the standalone benchmark package. Core Clippy passed with existing manifest and enum size warnings.
- The standalone benchmark adapter passed six integration tests, including continuation paging and the flat 100,000-entry listing.
