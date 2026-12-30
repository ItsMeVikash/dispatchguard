# ADR-0020: Public invocation result and context contract

**Date**: 2026-12-30
**Status**: accepted
**Deciders**: Project owner

## Context

PRD §§5.2 and 14.1 name a trusted `correlation_id` and direct result fields that the current API does not fully expose. The Rust core already owns state and retry semantics, while PyO3 and Python must not infer certainty or expose raw transport details. ADR-0005, ADR-0006, and ADR-0019 set the FFI, async API, and model-visible boundaries.

## Decision

Add an optional, trusted host-supplied `correlation_id` through Python, PyO3, and core policy input while preserving current constructors. It is not authority, approval or idempotency material, journal or audit content, or model output.

Add direct, additive host result fields for core-owned `outcome_certainty`, redacted `evidence`, normalized `error`, and `audit_event_id`. Certainty uses `CONFIRMED_SUCCESS` for `SUCCEEDED`, `REPORTED_FAILURE` for `FAILED_REPORTED` even when its effect is uncertain, `UNKNOWN` for post-dispatch unknown or cancellation, `CONFIRMED_NO_EFFECT` only when non-dispatch is proven, and `None` for nonterminal states. The `error` is an immutable redacted category plus existing reason code, populated for classified execution or validation errors; it describes an observation and never changes certainty. Categories form a closed, documented vocabulary with a safe `Other` fallback. Evidence uses core redacted codes; raw exceptions and provider payloads do not cross this result surface.

PyO3 only converts these values and the Python API only exposes them. The Pydantic AI model-visible mapping retains its existing fixed redacted fields. Existing execution states, transitions, retry decisions, unresolved-action guard, permit checks, journal durability, and approval binding do not change.

## Alternatives Considered

### Document indirect mappings without direct fields

- **Pros**: No new result surface.
- **Cons**: Leaves the public API different from the PRD and makes callers infer meaning from audit metadata or reason codes.
- **Why not**: The owner chose direct, additive PRD fields.

### Classify result certainty or errors in Python

- **Pros**: Smaller native result change.
- **Cons**: Duplicates core semantics and risks turning ambiguous outcomes into failures.
- **Why not**: The core is the authority for state, effect uncertainty, and replay decisions.

### Expose new error and evidence fields to the model

- **Pros**: More detail in agent tool output.
- **Cons**: Expands the model-visible information surface without enforcing replay safety.
- **Why not**: The existing model-safe message and core guard provide the selected boundary.

## Consequences

### Positive

- Host callers receive the PRD result contract directly and can correlate trusted policy input without changing existing calls.
- A reported failure with uncertain effect remains visibly different from confirmed no-effect, and error classification cannot override the guard.

### Negative

- Core, PyO3, Python stubs, public documentation, and FFI tests must evolve together.
- The category vocabulary becomes a compatibility commitment requiring review when extended.

### Risks

- A category or evidence-code mapping could imply certainty it does not prove. Exhaustive core mappings and cross-boundary failure tests must preserve unknown and uncertain reported outcomes.
- Redacted error or correlation data could leak into audit, journal, or model output. Canary tests and a scoped threat model must verify the boundary.

This ADR follows [ADR-0002](0002-core-state-transitions.md), [ADR-0005](0005-ffi-errors-panics-and-gil.md), [ADR-0006](0006-async-python-invocation-api.md), and [ADR-0019](0019-pydantic-ai-guarded-tool-boundary.md).
