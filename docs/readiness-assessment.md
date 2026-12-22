# DispatchGuard readiness assessment

**Reviewed 2026-12-22. Status: development-stage execution safety layer; not ready for production tool execution.** This is an evidence review against the [PRD](PRD.md) and its release criteria in sections 15, 17, and 19, not a penetration test or a certification. The scope and reporting choices were confirmed in the [OpenSpec decision record](../openspec/changes/archive/2026-12-19-cross-platform-validation-hardening/grill-qa.md).

## What the current build proves

The [Rust core](../crates/dispatchguard-core/src/runtime.rs) and [SQLite journal](../crates/dispatchguard-core/src/journal/sqlite.rs) durably record `DISPATCHING` before a Python callable runs, require a single-use permit, preserve an explicit unknown outcome, and block replay after an ambiguous effectful result. The [trusted contract model](../crates/dispatchguard-core/src/contract.rs) validates registration input, and the [fingerprint module](../crates/dispatchguard-core/src/fingerprint.rs) computes three versioned JCS-based hashes. The Python binding provides typed errors and releases the GIL for native work. Security, fault, FFI, and conformance tests exercise these behaviors, including canary redaction and kill recovery.

Local verification on 2026-12-19 passed Rust formatting, Clippy, workspace tests, full Python pytest (62 passed, one normal-build skip for the feature-gated panic test), Ruff, strict mypy, `cargo deny check`, and `cargo audit` against the then-current RustSec database. Passing checks do not prove absence of defects. Existing bounded canonicalization and contract-hash fuzz campaigns are recorded in [validation.md](validation.md); they are not exhaustive. The separate panic-injection test passed on a feature-gated local wheel in the earlier validation record.

The pre-fix [three-platform wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50316059393) passed Linux and macOS but failed Windows during Python test collection because the contract vector loader decoded UTF-8 text using cp1252. The repaired [full-suite wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50454030380) passed Linux x86_64, macOS arm64, and Windows x86_64: each job passed the Rust workspace suite, clean-installed the normal wheel, passed full Python pytest (62 passed and one expected normal-build skip), and passed the panic-injection test from a separate feature-gated wheel (one passed). This historical run covered that binary's claimed wheel targets; it did not complete the missing P0 controls or release criteria. The approved [delivery delta](../openspec/changes/archive/2026-12-19-cross-platform-validation-hardening/specs/walking-skeleton-delivery/spec.md) defines this test gate.

The newer [FR-004 wheel run for commit `38f8c01`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50736241859) passed the same Rust, full Python, and isolated panic-test steps on all three targets. Local full pytest passed 75 tests with one expected normal-wheel skip; the [validation record](validation.md) and [schema profile](schema-validation.md) describe the new input checks and their limits. This run is current-binary evidence for the FR-004 slice, not a production release verdict.

The FR-005 policy and approval code has local Rust, Python, security, fault, and cross-language vector evidence recorded in [validation.md](validation.md). The [CI run for commit `8e902f0`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50785974191) passed its Rust, clean-installed full Python, and isolated panic wheel steps on Linux x86_64, macOS arm64, and Windows x86_64. This is current-binary evidence for the callable path, not a production release verdict.

## P0 requirement status

“Implemented” below means the present slice has focused tests; it is not a release-quality verdict. “Partial” identifies an implemented subset. The [PRD](PRD.md) remains authoritative if this summary lags the code.

| PRD ID | Current evidence | Status |
| --- | --- | --- |
| FR-001 | Trusted, explicit callable contracts register with stable IDs. | Implemented for the callable path |
| FR-002 | Sync and awaitable Python callables, including async callable objects, pass local tests and the current three-platform wheel suite. | Implemented for the callable path |
| FR-003 | Official MCP SDK adapter and negotiation are absent. | Not implemented |
| FR-004 | Offline Draft 2020-12 input validation, bounded admission, and redacted invalid results pass local tests and the current three-platform wheel matrix. | Implemented for the current input path |
| FR-005 | Rust/Python tests cover bounded policy callbacks, redacted decisions, single-use bound approvals, and atomic nonce/dispatch persistence; the current three-platform wheel matrix passed. | Implemented for the callable path |
| FR-006 | Core represents unknown outcomes and sets the unknown flag. | Implemented for the current path |
| FR-007 | Unresolved-action guard blocks ambiguous effectful replay; the complete retry matrix and framework behavior are pending. | Partial |
| FR-008 | Deadline and cancellation states pass local tests and the current three-platform wheel suite; broader external adapter races remain open. | Implemented for the callable path |
| FR-009 | Per-runtime preflight, global/per-tool admission, and waiting limits pass local tests and the current three-platform wheel suite; the local load sample is not a capacity guarantee. | Implemented for the callable path |
| FR-010 | Strict JSON output normalization and withholding pass local tests and the current three-platform wheel suite. | Implemented for the callable path |
| FR-011 | Redacted audit metadata exists; full event fields and delivery/spool semantics are absent. | Partial |
| FR-012 | Three versioned JCS-based hashes and Rust/Python vectors exist; the current full-suite wheel matrix passes all three targets. | Implemented for the current slice |
| FR-013 | SQLite write-ahead dispatch and crash recovery exist; the full journal interface and remaining reliability behavior are pending. | Partial |
| FR-014 | Minimal unresolved-action guard and authorized `resolve()` exist for the callable path. | Implemented for the current path |
| FR-015 | Framework adapter is absent. | Not implemented |
| FR-016 | Per-hash drift policy and review API are absent. | Not implemented |
| FR-022 | Rust core, PyO3 bindings, typed errors, panic tests, and the current three-platform wheel test matrix pass; later P0 integration and release evidence remain open. | Partial |

The remaining execution-limit race evidence, adapter behavior, and release gates make the current build unsuitable as a general authorization boundary for high-impact tools. The host must still enforce its own identity, authenticate approvers, and enforce source-system permissions. [OWASP's agentic tool guidance](https://genai.owasp.org/agentic-applications-2026/asi02-tool-misuse-and-exploitation/) calls for least privilege and action-level approval for high-impact actions. The local SQLite journal assumes a single process or writer and does not provide multi-replica deduplication.

## Performance evidence and limits

The local [Gate D script](../tests/benchmarks/local_gate_d.py) on macOS arm64, Python 3.11, a debug native build, 1,000 registered tools, 200 completed read-only calls, and local SQLite measured FFI-inclusive invocation p50 **0.544 ms** and p95 **0.634 ms** on 2026-12-19. A one-millisecond heartbeat alongside 100 calls measured excess delay p95 **0.186 ms**. These development-machine observations do not establish release-build speed, sustained concurrent throughput, bounded memory, multi-tenant fairness, or performance across wheel platforms. PRD section 15 requires those separate measurements and raw results before a release claim.

## Release and adoption blockers

- The current three-platform full-suite/panic wheel matrix passes, but future binaries and any additional claimed platforms require their own green evidence.
- Missing P0 behavior in the table must be implemented and validated, including the official MCP adapter and one framework adapter before broad plugin claims.
- PRD section 17 requires a threat model, stable evidence tables and error definitions, benchmark results, supply-chain review, SBOM, trusted publishing, and a license/dependency review. The repository currently has no `LICENSE`; [GitHub explains](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/licensing-a-repository) that public visibility alone does not grant open-source reuse rights.
- Gate C needs independent developer integrations; Gate E needs preference evidence from those participants. Neither has been evaluated. Gate D's historical walking-skeleton evidence is separate from the current binary's green wheel matrix. Gates A and B were retired by the owner.

The FR-005 policy and approval path passed its recorded CI gate. The newer callable-limit path has local measurements in [callable-limits.md](callable-limits.md) and passed the [three-platform wheel run for `b6ec802`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/51054892614). Later adapter integration must preserve the core's permit, authorization, uncertainty, and redaction rules. No current result establishes that MCP or framework integrations meet them.
