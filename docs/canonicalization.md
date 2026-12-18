# Canonical JSON boundary

The Rust core's `canonical::canonicalize_strict_json(&[u8])` returns RFC 8785 (JCS) UTF-8 bytes after applying DispatchGuard's strict JSON admission rules. It rejects duplicate property names, non-finite numbers, and numeric integers outside the IEEE-754 safe range; callers can represent a larger integer as a JSON string. Errors are typed and contain no input text. The function does not write to the journal or change the existing `arguments_hmac` path.

The [shared vectors](../tests/conformance/vectors/canonical_json.json) are checked by Rust and an independent, test-only Python reference. RFC 8785's `1E30` example is intentionally a rejection case here because it is an integral number beyond the project's accepted numeric range. The `reference/` code and its `rfc8785` dependency are outside the runtime wheel.

This change establishes canonical bytes only. FR-012's three contract hashes, their domain separation and algorithm version, ToolContract, and approval bindings remain future work. See [PRD §10](PRD.md) and the [archived OpenSpec change](../openspec/changes/archive/2026-12-18-jcs-canonicalization-vectors/proposal.md).
