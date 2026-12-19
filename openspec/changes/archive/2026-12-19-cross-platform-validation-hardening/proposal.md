## Why

The current contract-hash wheel fails its Windows clean-install test because the Python vector loader uses the machine's default text encoding; Linux and macOS pass. The project also needs a public, evidence-based account of which execution safeguards are implemented and which P0 and release criteria remain open before teams evaluate it for use.

This proposal follows the owner decisions in [grill-qa.md](grill-qa.md), the accepted [technical context](../../../project.md), and PRD sections [15, 17, and 19](../../../../docs/PRD.md) (primarily FR-012 and FR-022 validation).

## What Changes

- Decode shared contract-hash vectors explicitly as UTF-8 so all claimed wheel targets exercise the same bytes.
- Expand the existing Linux x86_64, macOS arm64, and Windows x86_64 wheel jobs to run `cargo test --workspace`, full `pytest -q` against a clean-installed wheel, and feature-gated native panic-injection tests on each platform. The fault-injection wheel is test-only.
- Update the validation and public status documents from observed CI results, including a concise readiness assessment of implemented safeguards, missing P0 controls, security and reliability limits, and performance evidence limits.
- Keep fuzz campaigns, dependency audits, and benchmarks as separate validation activities, with their actual evidence and limits stated accurately.

No public API, execution state, contract hash format, policy decision, journal schema, permit, or retry behavior changes. This change does not add approval, full schema validation, deadlines, output/concurrency limits, MCP, or framework adapters.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `walking-skeleton-delivery`: strengthen the claimed-wheel validation requirement to include the full Rust and Python suites and feature-gated panic tests on each existing target; require release-readiness claims to distinguish proven evidence from open criteria.

## Impact

- **Affected layers:** CI and test code, plus public validation and readiness documentation. Rust core, PyO3 behavior, Python public API, callable adapter behavior, integrations, and production reference behavior are unchanged.
- **Requirements and invariants:** Supports FR-012/FR-022 and PRD sections 15/17/19. The broader suite exercises AGENTS.md invariants 1–4, 6–11, especially deterministic hashes, deny-before-dispatch, replay guard, redaction, and panic containment; no invariant is relaxed. MCP `isError` (invariant 5) is not yet implemented, and prohibited claims (invariant 12) remain prohibited.
- **Primary risks:** Windows may expose additional test portability issues after collection succeeds; test-only panic builds must never be mistaken for release wheels; a green matrix must not be described as completion of missing P0 functionality or external Gates C/E.
- **ADR impact: none.** The accepted [ADR-0008](../../../../docs/adr/0008-first-wheel-matrix.md) platform matrix and ADR-0005 panic behavior remain unchanged. There is no decision here on state transitions, retry, durability, hash format, token format, FFI error mapping, permits, MCP version, dependencies, Python/Rust minimums, or public API.
