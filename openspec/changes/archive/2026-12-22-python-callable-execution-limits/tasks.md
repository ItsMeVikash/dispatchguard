## 1. Measure and fix the execution budget

- [x] 1.1 Add a reproducible local admission/output measurement script in `tests/benchmarks/` and record representative workloads for the finite defaults required by FR-008/009/010 and [ADR-0013](../../../docs/adr/0013-two-phase-callable-admission-and-deadline.md)/[ADR-0014](../../../docs/adr/0014-bounded-callable-output-withholding.md).
- [x] 1.2 Record the selected finite deadline, preflight, active-call, waiting, and output defaults and their measurement limits in `docs/` before exposing the configuration; reject invalid host limits with typed redacted errors.

## 2. Core state and admission boundary

- [x] 2.1 Extend legal pre-dispatch deadline/cancellation transitions and outcome tests in `crates/dispatchguard-core/src/state.rs` for FR-008 and the [callable limits spec](specs/python-callable-execution-limits/spec.md).
- [x] 2.2 Add no-permit policy preflight and its opaque invocation binding in `crates/dispatchguard-core/src/runtime.rs`; preserve `DENIED`/`AWAITING_APPROVAL` and zero-target paths under ADR-0011/0012/0013.
- [x] 2.3 Add per-runtime global/per-tool counted admission leases in `crates/dispatchguard-core/src/runtime.rs`; reject direct final dispatch without a matching active lease under FR-009 and [durable dispatch spec](specs/durable-tool-dispatch/spec.md).
- [x] 2.4 Split final authorization and journal commit in `crates/dispatchguard-core/src/runtime.rs`, including approval nonce atomicity, remaining-deadline check, policy/guard recheck, and conservative commit-race handling under FR-005/008/013/014.
- [x] 2.5 Add core-issued redacted pre-dispatch deadline, cancellation, and overload results in `crates/dispatchguard-core/src/runtime.rs`, with no dispatch row or permit for those paths.
- [x] 2.6 Add `output_withheld` and validated withholding reason to core result/audit types in `crates/dispatchguard-core/src/runtime.rs` and `audit.rs`, preserving definitive success and FR-010 certainty.

## 3. Native boundary

- [x] 3.1 Expose preflight handles, admission leases, final core check, and remaining-duration input through `crates/dispatchguard-py/src/lib.rs`; release the GIL, keep disk work off the event loop, and contain panics per [ADR-0005](../../../docs/adr/0005-ffi-errors-panics-and-gil.md) and [native boundary spec](specs/native-python-boundary/spec.md).
- [x] 3.2 Extend native finalization and result conversion in `crates/dispatchguard-py/src/lib.rs` for typed cancellation, overload, and output-withheld metadata without passing raw output into Rust.
- [x] 3.3 Update `python/dispatchguard/_native.pyi` for the new opaque native handles, methods, and Phase 3 result fields; remove or guard any native entry point that could bypass admission.

## 4. Python scheduling and callable behavior

- [x] 4.1 Add a thread-safe bounded preflight submission coordinator in `python/dispatchguard/` so policy work cannot accumulate in the default executor before FR-009 admission.
- [x] 4.2 Add a per-runtime, cross-loop admission coordinator in `python/dispatchguard/` with work-conserving FIFO waiting, global/per-tool caps, cancellation/expiry removal, and lease retention until worker or task exit, following [ADR-0013](../../../docs/adr/0013-two-phase-callable-admission-and-deadline.md).
- [x] 4.3 Extend `HostContext` and `Runtime.open`/constructor in `python/dispatchguard/runtime.py` for timezone-aware UTC deadline input, finite defaults, and trusted limit configuration; derive one monotonic effective deadline from Rust-validated contract limits.
- [x] 4.4 Rework `Runtime.invoke()` and `resume()` in `python/dispatchguard/runtime.py` across bounded preflight, admission, final native check, permit consumption, cancellation, and native-commit races; return core-issued results and keep approval wait outside the execution budget.
- [x] 4.5 Update `python/dispatchguard/adapters/callable.py` to execute sync targets in bounded workers and await returned awaitables, including async callable objects; reject known async generators at registration, classify unexpected returned generators and target-side cancellation as unknown, and never report an unawaited coroutine as success.
- [x] 4.6 Add bounded off-loop strict JSON output encoding in `python/dispatchguard/` and wire `OUTPUT_TOO_LARGE`, `OUTPUT_NOT_JSON`, and `OUTPUT_NORMALIZATION_TIMEOUT` to the core under [ADR-0014](../../../docs/adr/0014-bounded-callable-output-withholding.md).
- [x] 4.7 Extend the public `InvocationResult` in `python/dispatchguard/runtime.py` with `output_withheld` and `withheld_reason`, preserving value/flag distinction and existing callable API compatibility where specified in [grill-qa.md](grill-qa.md).

## 5. Behavioral, fault, security, and performance evidence

- [x] 5.1 Add Rust tests in `crates/dispatchguard-core/src/runtime.rs` for lease binding, final policy changes, approval double-resume, deadline/commit races, unknown certainty, and guard retention; retain the existing property and journal tests.
- [x] 5.2 Add Python/FFI tests in `tests/ffi/` for sync and awaitable targets, cancellation before/after commit, repeated cancellation, native panic containment, direct native bypass refusal, and multi-loop/thread admission.
- [x] 5.3 Add deterministic fault tests in `tests/fault_injection/` for journal lock/full/read-only during final dispatch, process kill after commit, worker continuation after timeout, and bounded 10× overload; do not weaken existing scenarios.
- [x] 5.4 Add callable evidence and output-cap conformance tests in `tests/conformance/`, including known success with withheld output and target-side cancellation, using the [Gherkin-style specs](specs/python-callable-execution-limits/spec.md).
- [x] 5.5 Extend `tests/security/` canary tests for withheld output, target errors, redacted deadline/overload reasons, approval-token reuse, and no raw output or credentials in audit, journal, logs, or errors.
- [x] 5.6 Measure and record bounded queue depth, task count, memory, event-loop delay, and throughput under sustained and 10× overload in `tests/benchmarks/`; report effectful journal latency separately from local validation.

## 6. Documentation and verification

- [x] 6.1 Update `README.md` and callable documentation in `docs/` for async execution, deadline/cancellation states, per-runtime limits, output withholding, the arbitrary-object compatibility change, and the fact that local cancellation does not stop remote effects.
- [x] 6.2 Update `docs/readiness-assessment.md` and `docs/validation.md` with implementation evidence and remaining FR-007/011/013/003/015/016 limits; do not claim production readiness or unmeasured performance.
- [x] 6.3 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check`, and `cargo audit`; record the results and any offline advisory limitation.
- [x] 6.4 Run `maturin develop`, `pytest -q`, `pytest tests/fault_injection tests/conformance -q`, `ruff`, and `mypy --strict`; retain the separate feature-gated panic wheel check and record results.
- [x] 6.5 Run strict OpenSpec validation and scoped verification; after an authorized push, confirm the full Linux, macOS, and Windows clean-wheel suite and update the validation record before sync/archive.
