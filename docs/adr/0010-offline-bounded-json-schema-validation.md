# ADR-0010: Offline bounded JSON Schema validation boundary

**Date**: 2026-12-19
**Status**: accepted
**Deciders**: Project owner

## Context

FR-004 requires Draft 2020-12 argument validation before policy and dispatch. The current core only parses strict JSON, and the Python API raises `InvalidInvocationError` for invalid input even though PRD §5.4 defines `REJECTED_INVALID`. Schema references, regular expressions, and input size can make a synchronous validation boundary expensive or unexpectedly network dependent. This decision follows the owner answers in [grill-qa.md](../../openspec/changes/archive/2026-12-21-json-schema-argument-validation/grill-qa.md).

## Decision

The Rust core validates input and optional output schema documents against Draft 2020-12 at registration and caches a compiled input validator. Omitted `$schema` means 2020-12. The v1 profile accepts self-contained local references and known keywords, treats `format` as an annotation, and rejects other dialects, external references, unknown keywords, and patterns requiring backtracking. A vetted Rust validator uses offline resolution and a linear-time regex engine; its exact version must meet Rust 1.100 and the dependency/license checks. Schema and argument size and nesting limits are measured, fixed, documented, and enforced before expensive work.

All invocation entry points validate the same strict JSON bytes in the core before scope computation, policy, or dispatch. Unknown tools, malformed JSON, schema mismatch, and input-limit failures yield a redacted `REJECTED_INVALID` result with stable `INVALID_INVOCATION` reason and zero target invocations. The core uses the existing `CREATED → REJECTED_INVALID` transition; no permit or `DISPATCHING` record is created. Rejected calls produce a redacted in-memory audit event; SQLite dispatch rows and durable audit delivery do not change. Python programmer misuse, trusted scope callback failure, and operational failures retain redacted typed exceptions. The PyO3 layer converts core data and contains panics; it does not implement schema semantics.

## Alternatives Considered

### Custom subset validator in the core

- **Pros**: Fewer dependencies.
- **Cons**: High risk of incomplete 2020-12 behavior and security-sensitive parser defects.
- **Why not**: A vetted, tested implementation is safer for a standard with many interacting keywords.

### Network or file reference resolution

- **Pros**: Accepts schemas distributed across systems.
- **Cons**: Adds network/file side effects, nondeterminism, and untrusted resource fetching at registration or invocation.
- **Why not**: The runtime needs a bounded, local authorization boundary.

### Keep invalid-input exceptions and unbounded validation

- **Pros**: Preserves the current Python API and avoids limit selection.
- **Cons**: Conflicts with PRD's terminal `REJECTED_INVALID` outcome and permits expensive inputs to monopolize the synchronous core.
- **Why not**: The current callable API is a development slice; FR-004 should establish the PRD behavior before adapters multiply.

## Consequences

### Positive

- Policy work can rely on an authoritative validated-argument boundary.
- Rejected calls never obtain a permit, and no external schema fetch can occur.
- Stable redacted results can be consumed consistently by future adapters.

### Negative

- Some valid Draft 2020-12 extensions and advanced regular expressions are rejected by the v1 profile.
- Callers relying on `InvalidInvocationError` for ordinary invalid invocations must handle `REJECTED_INVALID` results.
- A validator dependency and compiled per-tool state add binary size and memory use that must be measured.

### Risks

- The chosen crate or version may not satisfy Rust 1.100, license, offline, or profile tests; block implementation until those checks pass.
- Resource bounds chosen without representative measurement may reject useful tools or permit excessive work; document the measured baseline and regression tests.
- Errors could expose argument or schema values; use generic result codes and canary redaction tests at every boundary.
