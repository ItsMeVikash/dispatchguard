## 1. Core contract model (FR-001)

- [x] 1.1 Add `crates/dispatchguard-core/src/contract.rs` with typed ToolContract, source type, idempotency, retry policy, limits, scope identifier, redacted validation errors, and Rust tests for required fields, safe defaults, invalid declarations, and strict JSON schema roots. Follow [ADR-0004](../../../docs/adr/0004-minimal-policy-and-unresolved-action-guard.md) and the [trusted-tool-contracts spec](specs/trusted-tool-contracts/spec.md).
- [x] 1.2 Export the contract types from `crates/dispatchguard-core/src/lib.rs` without adding a crate or changing the synchronous, unsafe-free core boundary.
- [x] 1.3 Update `crates/dispatchguard-core/src/policy.rs` so each registry entry holds a validated contract, three computed hashes, and a separate principal allowlist; preserve duplicate-ID rejection and deny-by-default policy behavior. Add focused registry tests alongside the change.
- [x] 1.4 Update `crates/dispatchguard-core/src/runtime.rs` to compute hashes before atomic registry insertion and return them at registration; preserve existing immediate authorization, `DISPATCHING` commit, permit issuance, unknown outcome, and unresolved-action behavior under [ADR-0001–0004](../../../docs/adr/README.md).

## 2. Fingerprint format and conformance (FR-012)

- [x] 2.1 Add `crates/dispatchguard-core/src/fingerprint.rs` with fixed 32-byte digest types, the three ADR-0009 domain prefixes and versioned field objects, normalization, strict JCS admission, and typed redacted errors. Add Rust unit and property tests for field partition, defaults, Unicode order, isolation, and invalid JSON, following the [fingerprint spec](specs/contract-fingerprints/spec.md).
- [x] 2.2 Export fingerprint types from `crates/dispatchguard-core/src/lib.rs` and keep hashing semantics out of PyO3 and Python production code.
- [x] 2.3 Add accepted and rejected shared cases to `tests/conformance/vectors/contract_hashes.json`, pinning exact v1 SHA-256 bytes from [ADR-0009](../../../docs/adr/0009-versioned-tool-contract-fingerprints.md), including category changes, omitted/default fields, UTF-16 key order, malformed JSON, and unsafe integers.
- [x] 2.4 Add `reference/contract_hashes.py` as a test-only independent Python reference for the vector format; it may use the existing reference JCS path but must never be packaged as a runtime fallback.
- [x] 2.5 Add `tests/conformance/contract_hashes.rs` and its `[[test]]` entry in the core crate manifest to check all shared accepted/rejected vectors and category isolation against the Rust core.
- [x] 2.6 Add `tests/conformance/test_contract_hashes.py` to check the same vectors against the independent Python reference and expected digests.
- [x] 2.7 Add `fuzz/fuzz_targets/contract_hashes.rs` and its target entry in `fuzz/Cargo.toml` to fuzz strict contract JSON admission and hash construction; keep the existing canonical JSON and strict JSON fuzz targets intact.

## 3. Python and native registration boundary (FR-001, FR-012)

- [x] 3.1 Add `python/dispatchguard/contract.py` with frozen ToolContract and immutable ContractHashes data carriers and typed field declarations; production hashing remains in Rust. Follow the [C4 component view](design.md) and [ADR-0005](../../../docs/adr/0005-ffi-errors-panics-and-gil.md).
- [x] 3.2 Update `crates/dispatchguard-py/src/lib.rs` so native registration accepts serialized contract bytes and a trusted allowlist, releases the GIL for core validation/hashing, returns three Rust digests, and maps malformed/duplicate inputs and contained pre-dispatch panics to stable redacted Python errors. Preserve the existing after-dispatch panic mapping under ADR-0005.
- [x] 3.3 Update `python/dispatchguard/runtime.py` to accept `ToolContract`, target, allowlist, and optional scope callback, snapshot JSON data before native transfer, derive default scope from trusted principal context, and retain the callable only after successful native registration. This crosses Python → PyO3 → core solely for trusted data conversion and hash retrieval; policy and hashing remain in the core.
- [x] 3.4 Update `python/dispatchguard/_native.pyi` for the new native registration signature, returned hashes, and stable typed errors without changing the async invocation boundary in [ADR-0006](../../../docs/adr/0006-async-python-invocation-api.md).
- [x] 3.5 Export the new public types from `python/dispatchguard/__init__.py` and update its documented public API list.

## 4. Security, failure, and FFI regression evidence

- [x] 4.1 Update `tests/security/core_security.rs` for default `UNKNOWN` effect/failure semantics, annotation non-authority, redacted canary diagnostics, deny-before-dispatch, permit enforcement, and unchanged unknown/guard outcomes after contract-backed registration.
- [x] 4.2 Update `tests/security/test_redaction.py` for canaries in contract schema, annotations, metadata, malformed inputs, and native errors; assert no canary appears in errors, audit, journal, or logs, and rejected calls invoke no target.
- [x] 4.3 Update `tests/ffi/test_callable.py` for the breaking Python registration shape, immutable returned hashes, invalid/duplicate/MCP-source rejection, and zero target invocations on every rejected registration.
- [x] 4.4 Update `tests/ffi/test_panic_injection.py` for registration panic containment and unchanged post-dispatch unknown outcomes.
- [x] 4.5 Update `tests/ffi/test_event_loop.py` for GIL release during hashing and unchanged off-loop disk work.
- [x] 4.6 Update `tests/fault_injection/kill_recovery.rs` to use explicit contracts while preserving unknown recovery and guard assertions.
- [x] 4.7 Update `tests/fault_injection/test_journal_lock.py` to use explicit contracts and assert durable-before-dispatch and zero target calls on journal failure. Do not weaken existing fault cases.
- [x] 4.8 Update existing registration fixtures in `crates/dispatchguard-core/src` to construct explicit contracts while preserving their original behavior.
- [x] 4.9 Update `tests/benchmarks/local_gate_d.py` to construct an explicit contract while preserving its original measurement intent.

## 5. Documentation and verification

- [x] 5.1 Update `README.md` with the new public `ToolContract` registration example, returned hash meaning, and scope identifier requirement, without promising behavior beyond this slice.
- [x] 5.2 Update `docs/canonicalization.md` with the accepted ADR-0009 hash envelope, normalized field sets, and version compatibility rule; keep PRD §10 and [grill-qa.md](grill-qa.md) aligned.
- [x] 5.3 Check `crates/dispatchguard-core/Cargo.toml`, `Cargo.lock`, and `fuzz/Cargo.toml` for dependency changes. If a new dependency is genuinely required, look up its current version with cargo tooling, justify it in `docs/dependencies.md`, and verify an Apache-2.0-compatible license before use.
- [x] 5.4 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`; fix all failures.
- [x] 5.5 Run `cargo deny check && cargo audit`; fix or document any issue according to repository policy.
- [x] 5.6 Run `maturin develop`, `pytest -q`, and `pytest tests/fault_injection tests/conformance -q` in the supported Python environment; run `ruff` and `mypy --strict` for changed Python code.
- [x] 5.7 Run the contract-hash coverage-guided fuzz target, then `openspec validate trusted-tool-contract-hashes --strict`; inspect the [Gherkin scenarios](specs/trusted-tool-contracts/spec.md) against test evidence and record remaining limits in `docs/validation.md`.
