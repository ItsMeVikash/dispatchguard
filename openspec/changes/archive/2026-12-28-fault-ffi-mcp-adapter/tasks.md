## 1. Step 5 callable/core fault and FFI evidence (FR-013/022)

- [x] 1.1 Add a deterministic journal-step failpoint inventory and kill/restart harness under `tests/fault_injection/`; cover every existing dispatch, approval nonce, guard, and finalization transaction and assert recovery certainty. See `fault-ffi-evidence`, ADR-0001/0002/0012.
- [x] 1.2 Add disk-full, SQLite lock, failed commit, and read-only journal cases to `tests/fault_injection/`; assert zero target calls before dispatch and unknown after possible dispatch. See `durable-tool-dispatch`, FR-013.
- [x] 1.3 Expand `tests/ffi/` panic injection before and after durable dispatch; assert process survival, typed redacted errors, unknown flag, and guard behavior. Core→PyO3 boundary: preserve certainty through exception conversion. See ADR-0005, `native-python-boundary`.
- [x] 1.4 Add concurrent-thread and multiple-event-loop admission/approval/guard stress tests to `tests/fault_injection/`; prove one permit per attempt and no capacity bypass. Python→PyO3→core boundary: all loops share one runtime's counters.
- [x] 1.5 Add measured 10× overload tests to `tests/fault_injection/`; assert bounded active/waiting work, redacted `OVERLOADED`, and zero target calls for rejected jobs. See FR-009, `fault-ffi-evidence`.
- [x] 1.6 Run the dedicated 10,000-case panic/fuzz and kill-at-every-journal-step campaign with recorded seed, command, platform, and result in `docs/validation.md`; repair only invariant defects found before starting task group 2. Preserve all existing fault tests.
- [x] 1.7 Add a bounded panic/fault smoke job to each Linux, macOS, and Windows wheel workflow in `.github/workflows/`; keep full campaign as a separate reproducible required gate.

## 2. Step 6 dependency and official-SDK feasibility gate (FR-003/022)

- [x] 2.1 Verify the exact official `mcp` SDK v2 minimum and latest releases, Python requirements, license, and public transport hooks in a disposable proof under `tests/conformance/`; demonstrate permit-before-first-byte, no redirects, explicit proxy choice, byte-capped streaming, and typed pre-byte/post-byte evidence. Python adapter→SDK boundary: stop for architecture review if a supported hook cannot preserve these guarantees. See ADR-0015.
- [x] 2.2 Record the verified SDK lower/upper version range and modern/legacy negotiation behavior in `docs/dependencies.md`; update `pyproject.toml` only after the proof and run minimum/latest dependency resolution. Justify the dependency and its transitive licenses.
- [x] 2.3 Verify the XChaCha20-Poly1305 crate and transitive dependencies against Rust 1.100, Apache-2.0-compatible licenses, and `cargo deny`; add the reviewed dependency to `crates/dispatchguard-core/Cargo.toml` and lockfile. See ADR-0018.

## 3. Core audit, attempt journal, and migration (FR-011/013)

- [x] 3.1 Define the v1 redacted audit schema, keyed argument HMAC, and purpose-separated encryption in `crates/dispatchguard-core/src/audit.rs`; add canary, tamper, nonce-uniqueness, and cross-tenant Rust tests. See `audit-delivery`, ADR-0018.
- [x] 3.2 Add versioned attempt, encrypted audit spool, and key-ID schema migration to `crates/dispatchguard-core/src/journal/sqlite.rs`; add transactional migration/rollback and same-key restart tests. See ADR-0016/0018.
- [x] 3.3 Implement one transaction for encrypted pre-dispatch audit plus `DISPATCHING` attempt and approval nonce where relevant in `journal/sqlite.rs`; test capacity/full/lock failures issue no permit or target call. Rust core→SQLite boundary: the journal is the atomic durability authority.
- [x] 3.4 Implement bounded tenant-scoped audit drain/ack and local health in `crates/dispatchguard-core/src/audit.rs` and journal API; test at-least-once event IDs, spool saturation, post-dispatch sink failure, and no state reinterpretation.
- [x] 3.5 Extend recovery in `journal/sqlite.rs` to convert unfinished attempts to unknown and preserve guard records without automatic retry; run kill after each new transaction step. See `durable-tool-dispatch`.
- [x] 3.6 Measure realistic encrypted-event sizes and drain batches, choose finite spool defaults, and document cap/latency/failure behavior in `docs/validation.md` and `docs/audit.md`.

## 4. Core drift pins and trusted MCP contract profile (FR-001/004/012/016)

- [x] 4.1 Add tenant/tool three-hash pins and append-only review history with atomic compare-and-swap plus audit to `journal/sqlite.rs`; test stale reviews, restart, and cross-tenant isolation. See ADR-0017, `contract-drift-review`.
- [x] 4.2 Implement structural, semantic, and local drift decisions and redacted diff in a focused core module; test REJECT, REQUIRE_REVIEW, restricted ACCEPT_WITH_AUDIT, and final pre-dispatch check. See PRD §10, ADR-0017.
- [x] 4.3 Add MCP-only `x-mcp-header` schema validation to `crates/dispatchguard-core/src/schema.rs`; accept only spec-valid statically reachable primitive paths matching the trusted server allowlist and keep callable/other-unknown-keyword rejection. Add property/security tests. See Q23, FR-004.
- [x] 4.4 Extend trusted MCP ToolContract construction in `contract.rs` and `fingerprint.rs` for stable server ID/tool name and target identifier, with routing declarations in structural extensions; verify JCS hashes against `reference/` vectors and tenant pins. See ADR-0009/0015.
- [x] 4.5 Add trusted reviewer authority to core registration/review APIs and denial tests for model-supplied or cross-tenant reviewers; no target call may occur while review is pending.

## 5. Core retry and idempotency authority (FR-007/014)

- [x] 5.1 Add optional trusted `intent_id`/`session_id` and canonical argument binding to core context; derive the purpose-separated key and reject same-key/different-argument conflicts. Test cross-tenant/principal separation and reordered-JSON equality. See ADR-0016, `retry-idempotency`.
- [x] 5.2 Implement exhaustive typed MCP evidence→state/retry decisions in `retry.rs`; verify each enumerated protocol code against 2026-07-28 spec text and leave unlisted codes unknown. Test `isError`, pre-byte, post-byte, 5xx, and SERVER_REJECTED.
- [x] 5.3 Implement same-invocation retry authorization in the core runtime with exact key/arguments, provider window, original deadline, finite attempt cap, and current policy/guard/drift checks; prove new invocations stay blocked. See amended AGENTS.md invariant 3, ADR-0016.
- [x] 5.4 Extend attempt-scoped permit issuance and finalization in `runtime.rs`; test fresh permit and journal/audit commit before every retry byte, one-use consumption, and no retry after restart. Rust core→SQLite boundary: each attempt has its own durable authorization point.

## 6. Thin binding and public host APIs (FR-003/007/011/016/022)

- [x] 6.1 Expose trusted MCP config, typed evidence, retry decision, drift diff/review, and audit drain/ack through `crates/dispatchguard-py/src/lib.rs` and `python/dispatchguard/_native.pyi`; keep state logic in Rust and release GIL for disk/crypto. Python→PyO3→core boundary: only redacted typed data crosses.
- [x] 6.2 Add optional host-only intent/session context and immutable MCP/review/audit API types to `python/dispatchguard/context.py` and public package exports; test that model arguments cannot set authority fields.
- [x] 6.3 Add `Runtime.register_mcp_server`, `diff`, `review`, audit drain/ack, and bounded credential-provider scheduling in `python/dispatchguard/runtime.py`; test timeout, exception, saturation, and no event-loop blocking. Python→core boundary: native controls final authorization.
- [x] 6.4 Add PyO3 failure and panic tests under `tests/ffi/` for new disk, drift, retry, and audit calls; assert stable error codes, no GIL held across commits, and unknown post-dispatch results.

## 7. Official-SDK MCP adapter and evidence suite (FR-003/007/008/009/010/016)

- [x] 7.1 Implement trusted endpoint, origin, redirect, proxy, and credential restrictions in a focused `python/dispatchguard/adapters/mcp.py` transport wrapper using supported official-SDK hooks; test canary credential and redirected endpoint isolation. Python→SDK boundary: no custom MCP protocol client.
- [x] 7.2 Implement modern `server/discover` and configurable legacy fallback, negotiated-version capture, cache metadata, and tool discovery in the MCP adapter; test minimum/latest SDK against stateless and legacy test servers.
- [x] 7.3 Implement definition refresh and final drift check timing in the MCP adapter using the core's durable pins; test registration, cache expiry, configured DESTRUCTIVE per-call check, and the documented residual race.
- [x] 7.4 Implement permit-gated `tools/call` with SDK transport evidence, separate finite wire-response and model-output caps, deadlines, cancellation, `isError`, structured content, and unsupported input-required mapping; test incomplete wire-cap outcome as unknown and complete model-cap outcome as succeeded-withheld.
- [x] 7.5 Implement HEADER/META/ARGUMENT provider-key injection and same-key bounded automatic retry only after a core decision, using jittered backoff within the original deadline; test no guarantee, expired window, changed arguments, and guard isolation.
- [x] 7.6 Run shared conformance and fault suites against modern and legacy paths under `tests/conformance/` and `tests/fault_injection/`; cover redirect/header abuse, transport cuts, server rejection, audit sink/disk failure, drift, cancellation, overload, output cap, panic, and zero target calls for invalid/denied/awaiting/guard-blocked cases.

## 8. Documentation and final verification

- [x] 8.1 Publish the observed MCP transport-event→state table and verified 2026-07-28 error codes in `docs/adapters/mcp.md`, with modern/legacy limitations, definition-swap race, provider-assertion risk, and no remote rollback or exactly-once claim. See ADR-0015/0016 and `mcp-tool-execution`.
- [x] 8.2 Update `README.md`, `docs/validation.md`, and `openspec/project.md` with actual implemented APIs, audit drain/key-ID operations, minimum/latest SDK evidence, and precise development/readiness status after tests pass.
- [x] 8.3 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check && cargo audit`, `maturin develop`, `pytest -q`, and `pytest tests/fault_injection tests/conformance -q`; record versions and results. Run property/fuzz targets for any canonicalization or JSON parsing changes.
- [x] 8.4 Run the dedicated 10,000-case fault/panic/fuzz gate and every kill-step case, plus Linux/macOS/Windows wheel smoke and minimum/latest official SDK matrices; record reproducible CI links before declaring done.
- [x] 8.5 Run strict OpenSpec validation, verify each scenario in all eight delta specs has a test and no invariant regressed, then sync and archive only after implementation and evidence are complete.
