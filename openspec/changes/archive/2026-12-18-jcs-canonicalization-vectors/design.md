## Context

The [approved proposal](proposal.md) adds the canonical-byte foundation of PRD FR-012. The current core has `strict_json::parse_strict_json(&[u8]) -> Result<Value, serde_json::Error>`, which rejects duplicate keys and unsafe numeric integers, but ordinary `serde_json` serialization is not RFC 8785. [ADR-0007](../../../../docs/adr/0007-python-and-rust-version-policy.md) sets Rust 1.100 and the dependency policy. [ADR-0001](../../../../docs/adr/0001-sqlite-dispatch-durability-and-recovery.md) and [ADR-0004](../../../../docs/adr/0004-minimal-policy-and-unresolved-action-guard.md) govern the existing journal HMAC, which this change leaves untouched.

## Goals / Non-Goals

**Goals:** A synchronous, safe Rust core function that converts strictly accepted JSON to canonical bytes; shared, independently checked Rust/Python vectors; property, fuzz, and security evidence for the boundary.

**Non-Goals:** ToolContract, three hashes, domain separation, journal migration, approvals, public Python/FFI exposure, adapters, or production use of the Python reference.

## Decisions

1. **Keep strict admission before JCS serialization.** The new core API takes input bytes, calls the existing strict parser once, then serializes the resulting value. This preserves duplicate-key and safe-integer rules. An API that accepts arbitrary `serde_json::Value` directly could bypass admission, so it is not the security boundary.
2. **Prefer a vetted Rust JCS crate behind an owned core API.** Check current version and transitive licenses, build with Rust 1.100, then run the vectors. This avoids maintaining ECMAScript number formatting and UTF-16 ordering by hand. If the candidate fails, evaluate a different compatible crate and update this design before adoption. No dependency may add unsafe code to the core crate or an async runtime.
3. **Use an independent, test-only Python reference.** Keep it under `reference/`, outside wheel packaging. It parses with duplicate-key detection and the same safe-number admission rules, then produces RFC 8785 bytes through a pure-Python implementation. Expected vector bytes are fixed in data files, so agreement between the two implementations alone cannot bless an incorrect result.
4. **Use a typed, redacted canonicalization error.** Distinguish invalid JSON/input from serialization failure without embedding raw source text or parser diagnostics that may contain input. No canonical input or output is persisted or logged by this API.
5. **Keep the FFI boundary unchanged.** No new value crosses PyO3, and no GIL or event-loop behavior changes. The new API does no disk I/O. Existing pre/post-`DISPATCHING` panic handling and typed Python error mapping under [ADR-0005](../../../../docs/adr/0005-ffi-errors-panics-and-gil.md) remain unchanged; any future FFI exposure must release the GIL for large inputs and preserve that policy.

## Risks / Trade-offs

- **Parser number representation changes numeric value** → Check RFC vectors and edge cases for negative zero, exponent thresholds, and safe-integer limits; reject values outside the admission policy.
- **Rust and Python agree on a shared mistake** → Store externally derived expected bytes from RFC 8785 examples and explicit edge cases, and compare each implementation independently to them.
- **Dependency compatibility or license fails** → Verify metadata, Rust 1.100 build, `cargo deny`, and `cargo audit` before accepting the crate.
- **Error text exposes arguments** → Use stable redacted error categories and a canary regression test.

## Migration Plan

Additive core-only code and test assets; no stored format or public API changes. Rollback removes the new module and test assets without migrating data. Keep `Cargo.lock` in sync with any accepted dependency.

## Open Questions

None requiring a product decision. The exact dependency version is selected from current registry metadata and accepted only after the checks above. Gates A and B continue independently under PRD §19.
