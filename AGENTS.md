# AGENTS.md

Instructions for AI coding agents (Codex and others) working in this repository.
Read this file fully before changing anything. Human contributors should read it too.

## 1. What this project is

**dispatchguard** is an embeddable, framework-neutral execution safety layer for AI agent tool calls.
It standardizes how applications authorize, execute, track, and recover from tool calls (MCP tools,
Python functions, later fixed HTTP APIs).

- Core: **Rust** (synchronous, no async runtime, no unsafe code).
- Bindings: **PyO3 + maturin** (Python extension module `dispatchguard._native`).
- Python layer: public API, asyncio integration, adapters (Python callable, MCP via the official Python SDK,
  one framework adapter).

The source of truth for requirements is `docs/PRD.md`. If code and PRD disagree, stop and ask; do not
silently pick one. Do not invent requirements.

Source hierarchy: the final PRD governs product requirements and validation thresholds; this file governs
engineering invariants; `openspec/project.md` records technical context; `openspec/config.yaml` governs
the specification workflow; approved ADRs record material architectural decisions; approved OpenSpec specs
record behavior. If an authoritative file is missing or these sources conflict, report it and pause the
affected decision. Do not reconstruct a missing source silently or let scaffold code override it.

Before implementation, use OpenSpec exploration to inspect existing specs and changes, then obtain approval
for a scoped proposal. Use `grill-me` for unresolved material decisions, ADRs for high-impact choices,
`c4-architecture` for cross-boundary design, and `gherkin-authoring` for behavioral acceptance criteria.
Preserve existing user changes; do not stage, commit, push, or alter OpenSpec workflow configuration without
authorization. Keep the PRD frozen unless the user explicitly authorizes a revision.

## 2. Non-negotiable invariants

These are the product. Violating one is a bug even if all tests pass. Every change must preserve them,
and every invariant needs a test that fails if it breaks.

1. **Unknown is not failure.** `UNKNOWN_AFTER_DISPATCH` must never be converted to a failure state, logged as
   a plain failure, or returned without its unknown flag.
2. **Journal before dispatch.** The core durably records `DISPATCHING` *before* any adapter writes the first
   byte. If that write fails, nothing is dispatched (fail closed) for effectful tools.
3. **No ambiguous effectful replay.** After an unknown outcome (or a reported failure with
   `failure_semantics = UNKNOWN`) on an effectful tool, the default retry decision is `DENY_RETRY`, and an
   `UnresolvedAction` record blocks new invocations for the same `(tenant_id, tool_id, scope_key)` until
   `resolve()` is called. The only exception is a core-authorized retry of the same invocation with identical
   canonical arguments and provider-enforced idempotency key inside its declared window; the guard continues
   to block every new invocation.
4. **`UNKNOWN` effect is effectful.** Unclassified tools are treated as effectful everywhere.
5. **MCP `isError` is `FAILED_REPORTED`, never "definite no-effect".**
6. **Authorization is checked immediately before dispatch**, inside the core, identically for every adapter.
   Deny by default if policy cannot be evaluated. Never trust model-supplied identity or MCP annotations.
7. **Adapters cannot bypass the core.** Dispatch requires a single-use `DispatchPermit` issued by the core after
   `DISPATCHING` is durable. The core refuses to finalize an invocation without its permit.
8. **Approvals are bound and single-use:** HMAC over invocation_id, tool_id, principal, agent, tenant,
   arguments hash, the three contract hashes, policy_version, approver, issued/expires, nonce.
9. **Secrets never leak:** no credentials, tokens, or raw arguments/results in audit events, journal rows,
   logs, errors, or panics. Keys stay in Rust memory, are zeroized, and compared in constant time.
10. **Deterministic hashing:** RFC 8785 (JCS) canonicalization; byte-identical across platforms, key order,
    and the Python reference implementation.
11. **No panic crosses the FFI boundary.** Panics become typed errors: before `DISPATCHING` fail closed;
    after it, `UNKNOWN_AFTER_DISPATCH`. The host process never aborts.
12. **Never claim exactly-once, remote rollback on cancellation, or multi-replica deduplication** in code
    comments, docs, errors, or the README. Local cancellation does not stop the remote side.

## 3. Repository layout

```
Cargo.toml                    workspace (exactly two crates; do not add crates without asking)
pyproject.toml                maturin build config
crates/dispatchguard-core/    Rust core (forbid(unsafe_code))
  src/ contract.rs schema.rs canonical.rs fingerprint.rs state.rs strict_json.rs
       runtime.rs policy.rs approval.rs audit.rs journal/{mod,sqlite}.rs lib.rs
crates/dispatchguard-py/      PyO3 module `_native` (thin: conversion, GIL release, panic containment)
python/dispatchguard/         Python package: runtime.py contract.py _scheduling.py _output.py adapters/
reference/                    pure-Python reference implementation (test vectors + baseline only; never shipped)
tests/                        security/ fault_injection/ conformance/ ffi/ benchmarks/
docs/                         PRD.md, validation.md, readiness-assessment.md, ADRs, architecture/
```

Keep the core small. Business semantics live in `dispatchguard-core`; the binding crate stays thin.

## 4. Commands

Run these before declaring any task done. If a command does not exist yet, create it (a `justfile` is
preferred) rather than skipping the check.

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check && cargo audit
maturin develop            # builds the extension into the active virtualenv
pytest -q                  # Python and FFI tests
pytest tests/fault_injection tests/conformance -q
```

Fuzzing and property tests (`cargo fuzz`, `proptest`) are required for canonicalization and JSON parsing.

## 5. Rust rules

- `#![forbid(unsafe_code)]` in `dispatchguard-core`. Unsafe in the binding crate needs a written justification
  and a test; ask first.
- The core is **synchronous and runtime-agnostic**. No tokio, no async-std, no global mutable state.
  The `Runtime` handle is `Send + Sync`.
- No `unwrap()`, `expect()`, `panic!`, indexing that can panic, or `unreachable!` on input-dependent paths.
  Return typed errors (`thiserror`). Tests may unwrap.
- Release profile keeps `panic = "unwind"` (required for panic containment). Do not change it.
- Use exhaustive `match` on state enums; no wildcard arms on `ExecutionState` or `RetryDecision`.
- State transitions go through one function that enforces the legal transition table. Illegal transitions are
  errors, not silent no-ops.
- Parse arguments as **strict JSON**: reject NaN, Infinity, duplicate keys, and integers outside the IEEE-754
  safe range unless provided as strings.
- Do not hardcode dependency versions from memory. Look up current versions with `cargo add` / `cargo search`,
  commit `Cargo.lock`, and keep an MSRV policy documented in `docs/`.
- Prefer small, well-named types over primitives for ids and hashes (newtypes).

## 6. Python and FFI rules

- Release the GIL for journal I/O, hashing, and large-input validation. Never hold it across a durable commit.
- Any core call that can touch disk must run off the asyncio event loop (executor or dedicated thread).
- Rust errors map to a stable Python exception hierarchy with error codes; no stringly-typed errors.
- Python code must not reimplement core semantics (states, retry decisions, hashing). If you need it, add it
  to the core and expose it.
- Wheels are `abi3` at the minimum Python version determined from the official `mcp` SDK's requirement.
  Free-threaded Python is not claimed in v1.
- The MCP adapter uses the official MCP Python SDK. Do not write a custom MCP client. Depend on it with a lower
  and upper bound and verify the exact version at implementation time.
- Python code: type hints everywhere, `ruff` and `mypy --strict` clean, `pytest` for tests.

## 7. Adapters

Each adapter ships an **evidence table** (observable transport event to execution state) and must pass the
shared conformance suite. Rule for all adapters: set `DISPATCHING` before the first write; anything not
*proven* pre-dispatch is unknown. For MCP 2026-07-28, verify every error code against the spec text before
adding it to the table; unlisted codes are treated as unknown. v1 does not advertise elicitation or sampling
capabilities; an unexpected input-required result maps to `FAILED_REPORTED` with
`UNSUPPORTED_INPUT_REQUEST`.

## 8. Testing requirements

- Every invariant in section 2 has at least one test that fails when the invariant is broken.
- Fault-injection scenarios in PRD section 15.1 are implemented as automated tests. Do not weaken or delete
  them to make a change pass.
- Adapter invocation counters must stay at zero for every denied, invalid, awaiting-approval, or guard-blocked
  case.
- Kill-recovery: kill the process at every journal step and assert consistent recovery.
- Canary secrets are injected into arguments, headers, errors, and outputs; assert they never appear in audit
  events, journal rows, or logs.
- Cross-language vectors: Rust core and `reference/` must produce byte-identical hashes for the shared set in
  `tests/conformance/vectors/`.
- No flaky tests. Use deterministic fault injection, not sleeps.

## 9. Security rules

- Treat all tool metadata, descriptions, arguments, and outputs as **untrusted data**.
- Never log or store raw credentials, auth headers, or full arguments/results by default. Use `arguments_hmac`.
- Network access is limited to host-configured, allowlisted HTTPS endpoints through the official MCP Python SDK for the MCP adapter. Loopback HTTP is permitted in tests only. Do not add shell execution or stdio MCP server installation; those are out of scope for v1.
- Do not add telemetry that sends data anywhere.
- When touching approval, guard, journal, canonicalization, or adapters, add or update tests in
  `tests/security/`.

## 10. Workflow for agents

1. Read `docs/PRD.md` sections relevant to the task. State which requirement IDs (FR-xxx) the task covers.
2. Make the smallest change that satisfies the task. Do not refactor unrelated code or rename public APIs.
3. Write or update tests first or alongside. Run the commands in section 4.
4. If a requirement is ambiguous, contradictory, or would break an invariant, **stop and ask** rather than guess.
5. Do not add dependencies without justification in the PR description; prefer the standard library and
   existing dependencies. Check licenses (Apache-2.0 compatible only).
6. Commit style: Conventional Commits (`feat:`, `fix:`, `test:`, `docs:`, `refactor:`, `chore:`). One logical
   change per commit.
7. PR description must include: requirement IDs, invariants touched, tests added, and any limitation or
   documentation update.

## 11. Definition of done

- All commands in section 4 pass locally.
- New behavior has tests, including at least one failure-path test.
- Public behavior changes are reflected in `docs/` and, if user-visible, `README.md`.
- No new `unsafe`, `unwrap`, or panics on input-dependent paths in the core.
- No invariant weakened. No claim added that contradicts section 2, item 12.

## 12. Build order (do not skip ahead)

1. **Walking skeleton:** state machine + SQLite journal + PyO3 bindings + one Python tool + wheels building in CI.
2. Contracts, JCS canonicalization, three hashes, cross-language vectors.
3. Policy allowlist, approval tokens, unresolved-action guard, `resolve()`.
4. Python adapter: deadlines, cancellation, concurrency limits, output limits.
5. Fault-injection and FFI suites (panic injection, kill-recovery, concurrency stress).
6. MCP adapter (2026-07-28 stateless HTTP, legacy fallback).
7. One framework adapter.
8. Packaging, docs, benchmarks (including Python reference baseline).

Gate D (PRD section 19) runs alongside step 1; Gates C and E require later external integration evidence.
Gates A and B were retired by the project owner and do not block the build order. Do not add P1/P2 features
(HTTP adapter, MRTR support, Tasks reconciliation, shared journals, standalone gateway, other-language
bindings) until P0 is complete.
