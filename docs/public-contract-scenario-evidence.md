# Public contract change: scenario evidence map

This maps the delta scenarios in `public-contract-release-evidence` to local checks or explicit documentation. A link to a raw record identifies the measured binary and fixture; it does not claim cross-platform behavior or release readiness.

## Public invocation contract

| Delta scenario | Evidence |
| --- | --- |
| Existing host call remains valid | `tests/ffi/test_policy_approval.py`, `tests/ffi/test_callable.py` |
| Trusted correlation reaches policy | `tests/ffi/test_policy_approval.py` |
| Spoofed correlation grants no authority | `tests/ffi/test_policy_approval.py`, `tests/security/core_security.rs` |
| Correlation cannot alter approval or idempotency binding | `tests/conformance/contract_hashes.rs`, `crates/dispatchguard-core/src/idempotency.rs` unit tests, `tests/ffi/test_policy_approval.py` |
| Correlation canary stays private | `tests/security/test_redaction.py`, `tests/security/test_pydantic_ai_boundary.py` |
| Successful action has withheld output | `tests/conformance/test_callable_evidence_limits.py`, core `runtime.rs` unit tests |
| Proven pre-dispatch failure has no effect | `tests/conformance/test_callable_evidence_limits.py`, `tests/fault_injection/test_callable_overload.py` |
| Reported remote failure may have acted | `tests/conformance/test_mcp_adapter_transport.py`, `tests/ffi/test_pydantic_result_boundary.py` |
| Lost response remains unknown | `tests/conformance/test_mcp_adapter_transport.py`, `tests/ffi/test_pydantic_result_boundary.py` |
| Local cancellation after dispatch remains unknown | `tests/conformance/test_callable_evidence_limits.py`, core `runtime.rs` unit tests |
| Approval has no completed outcome | `tests/ffi/test_policy_approval.py`, core `runtime.rs` unit tests |
| Audit ID does not imply delivery | `tests/ffi/test_policy_approval.py`, [public result contract](public-result-contract.md) |
| Timeout observation accompanies unknown effect | core `state.rs` and `runtime.rs` unit tests, `tests/conformance/test_mcp_adapter_transport.py` |
| Remote error is reported without an effect claim | `tests/conformance/test_mcp_adapter_transport.py`, core `state.rs` unit tests |
| Denial is a decision rather than an execution error | `tests/ffi/test_policy_approval.py`, core `runtime.rs` unit tests |
| Unknown safe error code uses a redacted fallback | core `state.rs` unit tests |
| Error canary is withheld | `tests/security/test_redaction.py`, `tests/ffi/test_panic_injection.py` |
| Journal cannot record dispatch | `tests/fault_injection/test_journal_lock.py`, `tests/fault_injection/kill_recovery.rs` |
| Invalid arguments cannot reach the target | `tests/security/test_redaction.py`, `tests/ffi/test_pydantic_result_boundary.py` |
| Permit precedes target write | `tests/security/core_security.rs`, `tests/fault_injection/kill_recovery.rs` |
| Missing or consumed permit cannot dispatch | `tests/ffi/test_callable.py`, `tests/security/core_security.rs` |
| Reworded replay is blocked | `tests/benchmarks/test_guarded_fault_fixture.py`, `tests/security/core_security.rs` |
| Unresolved actions remain tenant-isolated | `tests/security/core_security.rs`, `tests/ffi/test_pydantic_result_boundary.py` |
| Unclassified tool is treated as effectful | `tests/security/core_security.rs` |
| Authorization is checked at dispatch | `tests/security/core_security.rs`, `tests/ffi/test_policy_approval.py` |
| Bound approval cannot be reused or altered | `tests/ffi/test_policy_approval.py`, core `approval.rs` unit tests |
| Deadline expires before dispatch | `tests/conformance/test_callable_evidence_limits.py` |
| Caller cancels before dispatch | `tests/ffi/test_callable_limits.py`, `tests/conformance/test_pydantic_ai_approval.py` |
| Queue is full before dispatch | `tests/fault_injection/test_callable_overload.py` |
| Crash after dispatch remains guarded | `tests/fault_injection/kill_recovery.rs` |
| Canonical hashes remain deterministic | `tests/conformance/contract_hashes.rs`, `tests/conformance/test_contract_hashes.py` |
| Model output remains fixed and redacted | `tests/security/test_pydantic_ai_boundary.py` |

## Native Python boundary

| Delta scenario | Evidence |
| --- | --- |
| Context reaches trusted callback without persistence | `tests/ffi/test_policy_approval.py`, `tests/security/test_redaction.py` |
| Native result fields match the core | `tests/ffi/test_pydantic_result_boundary.py`, core `runtime.rs` unit tests |
| Native commit leaves the event loop responsive | `tests/ffi/test_event_loop.py`, `tests/ffi/test_panic_injection.py` |
| Large raw validation releases the GIL | `tests/ffi/test_pydantic_result_boundary.py` |
| Panic before dispatch fails closed | `tests/ffi/test_panic_injection.py`, `tests/ffi/test_panic_campaign.py` |
| Panic after possible dispatch stays unknown | `tests/ffi/test_panic_injection.py`, `tests/fault_injection/kill_recovery.rs` |
| Native error text stays redacted | `tests/security/test_redaction.py`, `tests/ffi/test_panic_injection.py` |

## Release benchmark evidence

| Delta scenario | Evidence |
| --- | --- |
| Reproduce the PRD local ceiling measurement | `tests/benchmarks/run_local_path.py`, [local raw record](benchmarks/local-path-macos-m2-2026-12-30.raw.json) |
| Effectful commit is reported separately | Same local raw record (`effectful_commit` samples) |
| Event-loop and memory limits are observed | Same local raw record (`resource` and heartbeat samples); no sustained-load guarantee |
| Callable comparison uses one effect fixture | `tests/benchmarks/run_callable.py`, [callable raw record](benchmarks/callable-macos-m2-2026-12-30.raw.json) |
| Framework comparison includes adapter cost | `tests/benchmarks/run_framework.py`, [framework raw record](benchmarks/framework-macos-m2-2026-12-30.raw.json) |
| MCP gateway hop is disclosed | `tests/benchmarks/run_mcp.py`, [MCP raw record](benchmarks/mcp-macos-m2-2026-12-30.raw.json) |
| Reference baseline is not shipped | `tests/benchmarks/check_wheel.py`, `.github/workflows/wheels.yml`; local normal-wheel check passed |
| Another reviewer recalculates the report | `tests/benchmarks/report.py`, `tests/benchmarks/test_report.py`, raw and summary records |
| Lost response tests duplicate dispatch | `tests/benchmarks/test_guarded_fault_fixture.py`, [callable fault cells](benchmarks/callable-macos-m2-2026-12-30.faults.json) |
| Drift and unauthorized calls are compared | `tests/benchmarks/test_mcp_paths.py`, `tests/benchmarks/test_guarded_fault_fixture.py`; unsupported comparator cells are explicit |
| Comparator cannot run equivalently | `tests/benchmarks/report.py`, `tests/benchmarks/test_guarded_fault_fixture.py`, fault record |
| Timing and gate claims remain scoped | [benchmark methodology](benchmarks/README.md), [readiness assessment](readiness-assessment.md) |

## Walking skeleton delivery

| Delta scenario | Evidence |
| --- | --- |
| Framework evidence is reported consistently | [adapter documentation](adapters/pydantic-ai.md), [readiness assessment](readiness-assessment.md) |
| Threat model covers the new host result surface | [threat model](threat-model.md) |
| Benchmark report does not complete release gates by itself | [readiness assessment](readiness-assessment.md), [validation record](validation.md) |
| Public examples match implemented fields | [README](../README.md), [public result contract](public-result-contract.md), `tests/ffi/test_policy_approval.py` |
| New wheel claim requires current evidence | [validation record](validation.md); the [three-platform wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52762542194) passed for `e9d89bf` |
