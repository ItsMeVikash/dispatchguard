The following tasks may be applied only after the proposed project context and the ADRs identified in [design.md](design.md) are approved. The [C4 boundary diagram](design.md#boundaries-and-trust-flow), the three [capability specs](specs/), and PRD FR-005–FR-007, FR-013–FR-014, and FR-022 govern this checklist. Creating proposal-level ADRs is a planning prerequisite, not an implementation task. Use `openspec-apply-change` when implementation is authorized.

## 1. Workspace and dependency setup

- [x] 1.1 Replace the root binary package with the exact two-crate Cargo workspace in `Cargo.toml`; preserve release `panic = "unwind"` and update `Cargo.lock`.
- [x] 1.2 Create `crates/dispatchguard-core/Cargo.toml` with justified, current, Apache-2.0-compatible dependencies and `#![forbid(unsafe_code)]` in `src/lib.rs`.
- [x] 1.3 Create `crates/dispatchguard-py/Cargo.toml` with PyO3 and a one-way dependency on the core; check current versions and licenses before adding them.
- [x] 1.4 Add `pyproject.toml` for maturin and `abi3` at the Python minimum established by the accepted version-policy ADR and official MCP SDK metadata.
- [x] 1.5 Document the accepted Rust MSRV, Python minimum, dependency rationale, and initially claimed wheel platforms in `docs/`.

## 2. Rust execution core

- [x] 2.1 Implement typed IDs, effect and failure semantics, execution states, and the accepted legal transition table in `crates/dispatchguard-core/src/state.rs`; add Rust tests for invalid transitions and preserved unknown outcomes (FR-006).
- [x] 2.2 Implement strict JSON boundary validation in `crates/dispatchguard-core/src/` with rejection of non-finite numbers, duplicate keys, and unsafe-range integers; add property and fuzz tests for parser failure paths (FR-022).
- [x] 2.3 Implement minimal trusted tool registration, host identity, scope key, and fail-closed pre-dispatch policy in core modules; test denied and invalid calls with zero target invocations (FR-005).
- [x] 2.4 Implement the versioned SQLite journal schema and durable `DISPATCHING` transaction in `crates/dispatchguard-core/src/journal/sqlite.rs`; test locked/full/write-failure paths with zero target invocations (FR-013).
- [x] 2.5 Implement startup recovery of unfinished `DISPATCHING` records and persistent tenant-scoped unresolved actions in the journal layer; test process kills at each journal step (FR-006, FR-013–FR-014).
- [x] 2.6 Implement the minimal guard, conservative retry decision, and authenticated `resolve()` transition in core modules; test reworded replay, unknown effect, reported failure with unknown semantics, tenant isolation, and unauthorized resolution (FR-007, FR-014).
- [x] 2.7 Implement invocation-bound, single-use `DispatchPermit` issuance only after trusted checks and durable dispatch recording; test missing, reused, and wrong-invocation permits (FR-022).
- [x] 2.8 Implement redacted journal and audit construction in core modules; inject canaries into arguments, headers, errors, and output and verify zero leakage in rows, events, logs, and errors (FR-013, FR-022).

## 3. PyO3 and Python callable path

- [x] 3.1 Implement typed Rust-to-Python exception and result mapping in `crates/dispatchguard-py/src/lib.rs`; keep state, guard, and retry semantics in the core (FR-022).
- [x] 3.2 Expose the opaque permit and core invocation operations through PyO3; release the GIL for journal I/O and large validation, and contain panics before and after `DISPATCHING` with FFI tests (FR-022).
- [x] 3.3 Add the minimal public Python API in `python/dispatchguard/` with trusted host context and one serialization of arguments to strict JSON bytes; test stable exception codes and absent secret data (FR-022).
- [x] 3.4 Add one synchronous callable adapter in `python/dispatchguard/adapters/` that requires a permit before calling the target; implement the Python evidence table from the design and test definitive success, reported failure, and ambiguous outcome (FR-006, FR-022).
- [x] 3.5 If an async-facing invocation entry point is exposed, schedule disk-touching native work off the event loop and test event-loop responsiveness under journal commits (FR-022).
- [x] 3.6 Add shared security, fault-injection, FFI, and Python conformance tests under `tests/` for every touched AGENTS.md §2 invariant, including adapter count zero for denied, invalid, and guard-blocked calls.

## 4. Delivery and validation evidence

- [x] 4.1 Add CI wheel jobs for the accepted first platform matrix; clean-install and run FFI-inclusive integration tests for each claimed wheel (FR-022, Gate D).
- [x] 4.2 Measure and record Gate D's FFI-inclusive local p95 at 1,000 tools, journal commit latency separately, event-loop stall, and panic containment; report the gate status from evidence (PRD §§15.3, 19).
- [x] 4.3 Record Gate A interview and Gate B hands-on comparison status and missing evidence without treating internal examples as external validation (PRD §19).
- [x] 4.4 Update `README.md` and relevant `docs/` pages to distinguish implemented behavior, known limitations, supported wheels, and validation status without unsupported execution guarantees.
- [x] 4.5 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`; resolve every failure.
- [x] 4.6 Run `cargo deny check && cargo audit`, verify licenses and advisories, and resolve every failure.
- [x] 4.7 Run `maturin develop` in the selected virtualenv, `pytest -q`, and `pytest tests/fault_injection tests/conformance -q`; resolve every failure.
- [x] 4.8 Run `openspec validate walking-skeleton --strict` and the `openspec-verify-change` workflow; confirm each spec scenario and touched invariant has evidence before declaring the change complete.
