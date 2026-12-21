## Why

The current runtime checks strict JSON syntax but does not validate invocation arguments against the registered `input_schema`. That leaves FR-004 incomplete and means the later policy interface cannot safely receive the validated arguments required by [PRD §5.3 and §7](../../../../docs/PRD.md). The [readiness assessment](../../../../docs/readiness-assessment.md) records this as a P0 gap.

## What Changes

- Validate trusted input and optional output schema documents against Draft 2020-12 at registration, then compile and retain an offline input validator in the Rust registry. Missing `$schema` means 2020-12; other dialects, external references, unknown keywords, and backtracking regex constructs are rejected under the locked v1 safety profile in [grill-qa.md](grill-qa.md).
- Validate every invocation's strict JSON arguments against the registered input schema before trusted scope computation, policy, permit issuance, or dispatch. Enforce measured, documented schema and argument size/depth limits. Schema validation stays in the Rust core; the binding only exposes it and Python schedules it off the event loop.
- **BREAKING:** Invocation attempts rejected for unknown tool, malformed JSON, schema mismatch, or an input limit return a redacted `InvocationResult` with terminal `REJECTED_INVALID` and stable `INVALID_INVOCATION` reason, instead of today's typed `InvalidInvocationError`. Programmer misuse and trusted scope callback failure remain redacted typed host errors. No rejected call dispatches or creates a SQLite dispatch row.
- Add focused conformance, security, property, fuzz, FFI, and Python regression tests, including zero target invocations and canary redaction. Document the validation profile and updated public behavior.

This change completes FR-004. It does not implement FR-005's three-way policy, approval tokens, output instance validation, drift review, or later adapters.

## Capabilities

### New Capabilities

- `argument-schema-validation`: Draft 2020-12 argument checks, self-contained schema profile, bounded inputs, and pre-dispatch rejection behavior.

### Modified Capabilities

- `trusted-tool-contracts`: registration now validates input and optional output schema documents and retains a compiled input validator.
- `native-python-boundary`: schema rejection returns a redacted state result while programmer and operational errors remain typed exceptions.
- `durable-tool-dispatch`: invalid invocation outcomes explicitly follow the existing `CREATED → REJECTED_INVALID` transition without issuing a permit or writing `DISPATCHING`.

## Impact

- **Affected layers:** Rust core contract registry and invocation path; thin PyO3 validation/result conversion; Python callable API orchestration and public result typing. The callable adapter's target behavior is unchanged. MCP and framework integrations and the test-only Python reference are unchanged.
- **Requirements and invariants:** FR-004, with FR-001 registration and FR-022 binding consequences; prepares FR-005. Preserves AGENTS.md invariants 1–4 and 6–11: invalid calls remain pre-dispatch with zero target invocations, existing policy/guard/permit and unknown-outcome rules remain authoritative, error/event content is redacted, and native panics stay contained. Invariants 5 and 12 remain unchanged.
- **Risks:** Incorrect schema dialect or reference handling, expensive validation, false assumptions about annotation-only `format`, accidental exposure of rejected values, and compatibility impact from the invalid-result API change. Locked choices and their alternatives are in [grill-qa.md](grill-qa.md).
- **ADR impact:** Required for the offline bounded validation profile, new dependency, and invalid-result public/FFI behavior. [ADR-0002](../../../../docs/adr/0002-core-state-transitions.md) already permits `CREATED → REJECTED_INVALID`; the proposed [ADR-0010](../../../../docs/adr/0010-offline-bounded-json-schema-validation.md) records the new boundary. No retry rule, journal schema or durability, hash/canonicalization format, approval token, DispatchPermit, MCP version/error mapping, wheel matrix, or Python/Rust minimum changes. The exact validator version and transitive licenses must pass the documented dependency policy before implementation.

The [technical project context](../../../project.md), [PRD §5.1, §5.3–5.4, §7, §12, and §14](../../../../docs/PRD.md), and owner decisions in [grill-qa.md](grill-qa.md) govern the design.
