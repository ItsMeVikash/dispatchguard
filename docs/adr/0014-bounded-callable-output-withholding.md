# ADR-0014: Bounded callable output and certainty-preserving withholding

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

The current callable adapter returns arbitrary Python objects and the Rust core has no output metadata. `max_output_bytes` is a validated contract field but is not enforced. PRD §§8, 12.2, and 14.1 require oversized output to be withheld without converting a confirmed outcome to failure. Output can contain secrets, and normalizing a large value can consume time or block an event loop. The [locked decisions](../../openspec/changes/archive/2026-12-22-python-callable-execution-limits/grill-qa.md) choose compact UTF-8 JSON as the v1 sizing representation.

## Decision

For a completed callable, Python performs bounded, strict JSON encoding off the event loop using compact UTF-8 bytes, no custom `repr()` or string coercion, and no non-finite numbers. The effective cap is the lower of a finite, host-configurable runtime default and the contract's `max_output_bytes` when present. The adapter checks the cap and deadline while encoding and withholds the value once either is exceeded. If a blocking encoder chunk continues after the caller's deadline, its worker retains an admission slot until it exits. This is post-hoc for in-process Python: the callable may already have allocated a large object; the cap limits model-visible output, not the callable's own memory use.

If encoding completes within the cap, the public result carries the JSON-compatible value. If it exceeds the cap, is not JSON-serializable, or runs out of normalization time after the callable definitively returned, the result keeps `SUCCEEDED`, sets `value=None` and `output_withheld=true`, and gives a stable redacted `withheld_reason`: `OUTPUT_TOO_LARGE`, `OUTPUT_NOT_JSON`, or `OUTPUT_NORMALIZATION_TIMEOUT`. A timeout while callable execution remains unresolved still follows ADR-0013's unknown-outcome rule. Raw result data and Python exception text never cross into Rust-owned audit or journal code.

PyO3 extends finalization with a typed withholding indicator and reason. Rust validates that metadata, constructs the final result and redacted audit event with `output_withheld`, and retains ownership of execution state and retry semantics. The Python `InvocationResult` adds `output_withheld` and `withheld_reason`; stable redacted deadline and overload reasons accompany the Phase 3 states. Full PRD §14.1 result expansion and durable audit delivery remain later FR-007/FR-011 work. Non-JSON-serializable Python objects that previously appeared as `value` are now withheld, which is a documented compatibility change.

## Alternatives Considered

### Size `repr(value)` or coerce to a string

- **Pros**: Accept nearly any Python object.
- **Cons**: Custom formatting can execute code, leak secrets, and produce unstable or misleading sizes.
- **Why not**: It is unsuitable for a deterministic output boundary.

### Return a truncated value

- **Pros**: Some content remains visible.
- **Cons**: The model might act on incomplete content as though it were complete.
- **Why not**: PRD §12.2 requires withholding, not silent truncation.

### Mark oversized output as a failed tool call

- **Pros**: Simple result mapping.
- **Cons**: A completed effectful call may be retried as if it failed.
- **Why not**: Output availability does not change execution certainty.

## Consequences

### Positive

- The result truthfully separates callable outcome from output availability.
- Raw output stays out of Rust audit and journal surfaces.
- The host has a deterministic size boundary and an explicit withheld flag.

### Negative

- Arbitrary Python objects lose direct value exposure unless the host converts them to JSON-compatible values.
- The post-hoc cap cannot prevent memory consumed by the callable before it returns.

### Risks

- Encoding a hostile or cyclic object can be expensive or raise; bounded off-loop normalization and redacted withholding contain it.
- A normalization timeout after a known success must not become `UNKNOWN_AFTER_DISPATCH`; tests distinguish it from execution timeout.
- Output can contain secrets even when below the cap; no runtime claim is made that size limits remove sensitive content or prompt injection.
