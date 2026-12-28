# Fault, FFI, audit, retry, drift, and MCP verification

This report covers the completed `fault-ffi-mcp-adapter` OpenSpec change, including the ADR-0018 audit byte correction. It is a development verification record, not a production readiness claim. The source requirements are PRD FR-003, FR-007, FR-011, FR-013, and FR-016, the eight change specs, and the accepted ADRs 0015–0018.

| Dimension | Checked evidence | Status |
| --- | --- | --- |
| Completeness | 40 of 40 tasks; final CI, scenario review, spec sync, and archive complete | Complete |
| Correctness | 21 added requirements and 71 scenarios across eight delta specs; mapped to the test groups below | Local and CI checks pass |
| Coherence | Official Python SDK transport, Rust-owned permit/state/retry/guard, tenant-scoped review pins, SQLite audit and journal transaction | Matches accepted design |

| Change spec | Requirements / scenarios | Primary implementation and automated evidence |
| --- | --- | --- |
| `audit-delivery` | 3 / 8 | `audit.rs`, `journal/sqlite.rs`; `tests/security/core_security.rs`, `tests/security/test_audit_delivery.py`, `tests/fault_injection/kill_recovery.rs` |
| `contract-drift-review` | 3 / 8 | `drift.rs`, `runtime.rs`, `journal/sqlite.rs`; core drift tests, `tests/security/core_security.rs`, `tests/ffi/test_mcp_runtime.py` |
| `durable-tool-dispatch` | 2 / 7 | `runtime.rs`, `journal/sqlite.rs`; core runtime tests, `tests/ffi/test_policy_approval.py`, `tests/fault_injection/kill_recovery.rs` |
| `fault-ffi-evidence` | 2 / 8 | `tests/fault_injection/`, `tests/ffi/test_panic_campaign.py`, `tests/ffi/test_panic_injection.py`, wheel and dedicated fault workflows |
| `mcp-tool-execution` | 4 / 14 | `python/dispatchguard/adapters/mcp.py`, `runtime.py`; `tests/conformance/test_mcp_sdk_probe.py`, `tests/conformance/test_mcp_adapter_transport.py`, `tests/ffi/test_mcp_runtime.py`, `tests/fault_injection/test_mcp_transport_faults.py`, credential tests |
| `native-python-boundary` | 2 / 9 | PyO3 binding and async runtime; `tests/ffi/test_panic_injection.py`, `tests/ffi/test_mcp_runtime.py`, `tests/ffi/test_callable_limits.py`, `tests/fault_injection/test_multithread.py` |
| `retry-idempotency` | 3 / 10 | `idempotency.rs`, `retry.rs`, `runtime.rs`; core module tests, `tests/security/core_security.rs`, `tests/ffi/test_mcp_contract_registration.py`, `tests/ffi/test_mcp_runtime.py` |
| `trusted-tool-contracts` | 2 / 7 | `contract.rs`, `fingerprint.rs`, `schema.rs`; core contract/hash/schema tests, shared Rust/Python vectors, `tests/ffi/test_mcp_contract_registration.py`, `tests/security/core_security.rs` |

The scenario review checks the relevant production branch and automated assertions for each local behavior scenario. The cross-platform evidence scenario passed the [Linux/macOS/Windows wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490512) and [dedicated fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490490) for commit `863ff9a`. Parameterized tests cover modern and legacy discovery, the three provider key routes, typed transport outcomes, and SDK versions 2.0.0 and 2.4.0. Shared callable admission tests exercise the same queue and final Rust authorization used by MCP; MCP tests additionally assert zero `tools/call` requests for invalid, denied, awaiting, and overloaded paths. The audit spool tests cover both definitive success and an unknown effect with a full spool. The restart test checks stable event IDs before acknowledgement. The concurrency test requires exactly one successful approval use and accepts redacted denial or explicit pre-dispatch overload for competing calls; 1,000 repeated local trials passed.

Local Rust formatting, Clippy, workspace tests, strict mypy, Ruff, full Python tests under both supported SDK versions, strict OpenSpec validation, 10,000-case panic tests, four 10,000-run fuzz targets, and kill-step recovery tests passed. The final-head [wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490512) passed Rust workspace tests, clean-installed full Python suites with both MCP SDK 2.0.0 and 2.4.0, and feature-gated panic tests on Linux x86_64, macOS arm64, and Windows x86_64. The [dedicated fault run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490490) passed every journal kill step, 10,000 caught FFI panics, and four 10,000-run coverage-guided targets. An exact vector test now pins the ADR-0018 derived key and associated-data bytes; the corrected head passed both CI workflows.

Remaining deployment limits are explicit in [the MCP evidence table](adapters/mcp.md) and [audit guide](audit.md): an observed definition can change after refresh, provider-enforced idempotency is an assertion by the provider, and local cancellation cannot roll back a remote effect. Gate C/E and a framework adapter remain future work.
