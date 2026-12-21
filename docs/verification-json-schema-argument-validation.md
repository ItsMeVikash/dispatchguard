# FR-004 argument validation verification

Verified 2026-12-21 for the archived [OpenSpec change](../openspec/changes/archive/2026-12-21-json-schema-argument-validation/proposal.md). Scope: FR-004 and the touched certainty, contract-registration, and Python-boundary requirements.

| Dimension | Result | Evidence |
| --- | --- | --- |
| Completeness | 14/14 tasks; two added and three modified requirements | [Tasks](../openspec/changes/archive/2026-12-21-json-schema-argument-validation/tasks.md), [synced argument spec](../openspec/specs/argument-schema-validation/spec.md) |
| Correctness | All 31 delta scenarios reviewed; no critical gap found | [Schema vectors](../tests/conformance/vectors/schema_validation.json), [Python conformance tests](../tests/conformance/test_schema_validation.py), [security tests](../tests/security/test_redaction.py), [FFI tests](../tests/ffi/test_callable.py), [Rust core](../crates/dispatchguard-core/src/schema.rs) |
| Coherence | Follows the approved [ADR-0010](adr/0010-offline-bounded-json-schema-validation.md) and [design](../openspec/changes/archive/2026-12-21-json-schema-argument-validation/design.md) | Compiled offline validators remain in the core; PyO3 transports typed results; the Python API schedules validation off the event loop. |

Local formatting, Clippy, workspace tests, full Python pytest (75 passed, one expected skip), fault/conformance tests, Ruff, strict mypy, cached dependency checks, strict OpenSpec validation, and a bounded 20,000-run schema-admission fuzz campaign passed. The [CI run for `38f8c01`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50736241859) passed on Linux x86_64, macOS arm64, and Windows x86_64; every job passed Rust tests, normal-wheel clean install with full Python tests, and the isolated feature-gated panic test.

No critical verification issue blocked archive. The native `begin` entry point independently rejects schema-invalid arguments with its typed pre-dispatch error; the public Python invocation returns the core-issued `REJECTED_INVALID` result. This preserves the direct-entry safeguard while keeping the public result contract. The [readiness assessment](readiness-assessment.md) records remaining P0 and release work. Local latency samples in the [validation record](validation.md) are not sustained or cross-platform performance claims.
