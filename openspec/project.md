# DispatchGuard technical project context

**Status: accepted technical context (updated 2026-12-30).** This file records the intended engineering context; it does not by itself approve an OpenSpec change or implementation. Product requirements and validation thresholds remain authoritative in `docs/PRD.md`. Engineering invariants and build order remain authoritative in `AGENTS.md`. If they disagree, stop the affected decision and ask.

## Current repository state

The walking skeleton is implemented in the exact two-crate Rust workspace, with a SQLite journal, PyO3 binding, Python package and callable adapter, tests, fuzz target, and three-platform wheel CI. Archived changes added strict-input JCS canonicalization, trusted ToolContracts and three hashes, bounded offline Draft 2020-12 argument validation, trusted policy and bound single-use approvals, and sync/awaitable Python callable execution with deadlines, admission, cancellation, and output withholding. The `fault-ffi-mcp-adapter` change implements core fault/FFI evidence, encrypted audit delivery, durable MCP drift pins, retry/idempotency, and the official-SDK MCP adapter. The [three-platform wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490512) passed full Python suites with MCP SDK 2.0.0 and 2.4.0; the [dedicated fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490490) passed on the same code commit `863ff9a`. The archived [`pydantic-ai-framework-adapter`](changes/archive/2026-12-30-pydantic-ai-framework-adapter/proposal.md) change adds an opt-in Pydantic AI guarded toolset with local provider-free tests; its [three-platform wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597) and [fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580836168) pass for commit `67b722b`. The accepted minimums are Rust 1.100 and Python 3.11 with `abi3-py311` wheels; see [dependency policy](../docs/dependencies.md) and [ADR-0007](../docs/adr/0007-python-and-rust-version-policy.md). The [validation record](../docs/validation.md) reports Gate D's walking-skeleton threshold met, Gates A/B retired by the owner, and Gates C/E not yet evaluated. The [callable-limits CI run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/51054892614) passed the Rust, full Python, and feature-gated panic-test matrix on Linux x86_64, macOS arm64, and Windows x86_64. This technical slice is not a production release.

## Purpose and scope

The archived [`public-contract-release-evidence`](changes/archive/2026-12-30-public-contract-release-evidence/proposal.md) change adds optional trusted correlation context and direct core-owned host result certainty, redacted evidence/error, and a constructed audit ID under ADR-0020. The [current-binary wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52762542194) passed on Linux x86_64, Windows x86_64, and macOS arm64, including clean-installed normal wheels and isolated panic wheels; the [10,000-case fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52762542139) passed for commit `e9d89bf`. The [benchmark evidence](../docs/benchmarks/README.md) contains callable, provider-free framework, and three-route loopback MCP latency samples, a pinned Dataoad reconciliation fault cell, and a 1,000-tool local-check record below the PRD §15.3 ceiling on one Mac. Comparator feature parity, cross-platform performance, external provider integration, and release packaging remain open. These results do not change Gate C/E or production status.

DispatchGuard is an embeddable execution safety layer for AI agent tool calls. It standardizes trusted authorization, validation, execution state and outcome certainty, retry safety, unresolved-action protection, contract integrity, deadlines, concurrency and output limits, and redacted audit across Python callables and MCP tools. It works within the host application and does not replace its agent framework or the official MCP Python SDK.

P0 is defined by PRD section 4 and FR-001 through FR-016 plus FR-022. Fixed HTTP, multi round-trip MCP, Tasks reconciliation, additional integrations, and shared or standalone infrastructure remain later priorities. PRD v1.2 retires Gates A and B. Gate D requires tested wheels; Gates C and E require later independent integration and product-form evidence. Do not claim a gate has passed without its evidence.

## Planned architecture and ownership

| Area | Responsibility |
| --- | --- |
| Host application | Supplies trusted principal, agent, tenant, policy context, contracts, and approval authority. Model output and MCP annotations are untrusted. |
| Python package | Public API, asyncio scheduling, deadlines, cancellation, concurrency admission, callable and MCP adapters, framework integration, audit sinks. |
| PyO3 binding | Thin conversion, GIL release, opaque permit exposure, typed error mapping, and panic containment. |
| Rust core | Contracts, strict JSON validation, JCS hashing, state machine, retry and guard decisions, policy, approval, permit issuance, journal, and redacted audit construction. Synchronous and runtime-agnostic. |
| SQLite journal | Default local durable record of dispatch, recovery, approval nonces, and unresolved actions. It does not provide multi-replica deduplication. |
| `reference/` | Pure-Python conformance vectors, differential checks, and benchmark baseline only; never a shipped fallback. |

Dependency direction: Python API and adapters → PyO3 bindings → Rust core. The core must not depend on Python, PyO3, adapters, agent frameworks, or an async runtime. The core forbids unsafe code. Execution semantics must not be reimplemented in the binding or Python layer. See PRD sections 14.3–14.5 and AGENTS.md sections 3, 5, and 6.

## Execution boundary

Authorization must use host-supplied identity and be checked immediately before dispatch. Effect class `UNKNOWN` is treated as effectful. The core must durably journal `DISPATCHING` before an adapter writes any request byte and only then issue a single-use invocation-bound `DispatchPermit`. An ambiguous effectful outcome stays `UNKNOWN_AFTER_DISPATCH`; unsafe replay is blocked by an unresolved-action record until `resolve()`. MCP `isError` is `FAILED_REPORTED`. Raw secrets and arguments/results must not enter journal, audit, logs, or errors. Local cancellation does not stop a remote side effect. See PRD sections 5, 7, 8, 12, and 15 and all AGENTS.md section 2 invariants.

## Engineering workflow

Use OpenSpec 1.4.1's installed `spec-driven` artifact workflow. Inspect actual CLI status and instructions instead of assuming artifact paths. Each proposed change cites FR IDs and touched invariants; material decisions require review and an ADR where appropriate. Use Gherkin for observable acceptance examples and shared conformance tests for adapters. Keep the PRD frozen unless the user authorizes revision. Follow the walking-skeleton-first order in AGENTS.md section 12.

## Decisions still requiring evidence

ADR-0019 selects Pydantic AI for FR-015; public hook probes and the full local integration suite pass with the exact pinned 2.84.0 Slim release on macOS arm64. The [optional wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597) passed on the first three wheel platforms; provider integration and Gates C and E still require evidence under PRD section 19. The first CI-tested wheel matrix is Linux x86_64 manylinux, macOS arm64, and Windows x86_64 under [ADR-0008](../docs/adr/0008-first-wheel-matrix.md); later platforms need their own evidence. PRD section 14.4 uses illustrative `tool-runtime` paths, while this repository and AGENTS.md use `dispatchguard` names; retain the repository's name when planning paths without changing PRD text. The candidate Apache-2.0 release license has no committed `LICENSE` file.
