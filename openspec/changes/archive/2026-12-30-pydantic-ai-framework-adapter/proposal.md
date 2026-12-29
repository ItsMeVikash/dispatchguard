## Why

The core and MCP/callable paths have fault and wheel evidence, but [FR-015](../../../../docs/PRD.md) remains absent: a Pydantic AI agent can still call tools outside DispatchGuard and may turn an ambiguous outcome into another model call. This change supplies one guarded framework integration and closes the FR-007 model replay boundary without changing the existing transport retry rules. It follows the [technical context](../../../project.md), [PRD §§5.5, 14.2, 19](../../../../docs/PRD.md), and [locked decisions](grill-qa.md).

## What Changes

- Add an optional Pydantic AI adapter-owned toolset for explicit DispatchGuard tool IDs and a guarded-agent setup check that rejects other executable tools. Every executable parsed call in that agent reaches `Runtime.invoke`; framework-rejected malformed calls reach no target. The adapter never invokes targets or retries runtime results itself.
- Preserve `UNKNOWN_AFTER_DISPATCH` and uncertain-effect `FAILED_REPORTED` as neutral, structured, non-retryable model results with fixed redacted escalation text. Use Pydantic `ToolFailed` only for core-classified reported failures without uncertain effect. An unresolved action continues to block model replays, including reworded calls, until authenticated resolution.
- Bridge `AWAITING_APPROVAL` to Pydantic deferral while the host retains invocation, arguments, authenticated approver, and `Runtime.resume` authority. Use trusted host-supplied `HostContext`; Runtime deadlines govern tool calls, with agent-run cancellation propagated to the host.
- Add only the core/FFI/public-result support this adapter needs: core-owned `effect_uncertain`, `do_not_retry`, and `model_message`; a read-only registered-tool definition API; and Rust-backed raw-JSON validation where Pydantic exposes raw model arguments. These are additive public APIs, not new execution states or retry authority.
- Add conformance, security, FFI, and framework tests for permit gating, no target call after denial/invalidity/approval wait/guard block, unknown preservation, approval binding, cancellation, canary redaction, and replay across framework runs. Record an adapter evidence table and update documentation for installation, usage, limits, safety boundaries, and actual test evidence.

## Capabilities

### New Capabilities

- `pydantic-ai-tool-execution`: Guarded registration, invocation, outcome mapping, deferral, cancellation, and framework replay behavior.

### Modified Capabilities

- `native-python-boundary`: Add core-owned result metadata and Rust-backed raw-JSON validation across PyO3 without disk I/O on the event loop.
- `trusted-tool-contracts`: Expose read-only definitions for already registered, trusted tool IDs without adding dispatch authority.
- `durable-tool-dispatch`: Specify model-safe non-retryable result metadata for ambiguous effectful outcomes and guarded framework replays.
- `argument-schema-validation`: Preserve strict-JSON rejection when raw framework arguments are available, before any lossy framework parsing.

## Impact

**Requirements and outcome.** FR-015 and the framework side of FR-007 are primary; regression coverage preserves FR-001/002/003/004/005/006/008/010/013/014/016/022. This is a framework-adapter-only product slice. It adds no second framework, HTTP adapter, MRTR, Tasks reconciliation, gateway, or release claim. Gate D's historical result is unchanged; Gates C/E remain unevaluated under PRD §19.

**Layers.** Rust core owns new certainty/message metadata and raw JSON checks; PyO3 exposes them and a read-only contract projection while retaining GIL release, typed errors, and panic containment; Python API exposes additive fields and definitions; `python/dispatchguard/integrations/` owns the Pydantic bridge. Callable and official-SDK MCP targets remain behind Runtime and their existing permits. `reference/` needs no shipped changes; test-only vectors may cover metadata. The Pydantic dependency is optional and bounded after exact-version, Python 3.11, license, and minimum/latest hook probes. No journal schema, contract hash, approval-token format, MCP protocol mapping, Rust/Python minimum, or wheel target changes are proposed.

**Invariants.** [AGENTS.md §2](../../../../AGENTS.md) items 1–7 are exercised at the framework boundary: unknown stays unknown; durable `DISPATCHING` and single-use permits precede targets; uncertain effectful replay remains core-guarded; unknown effect stays effectful; MCP `isError` remains `FAILED_REPORTED`; authorization stays final and trusted. Items 8–11 require approval-binding, redaction, deterministic raw-JSON/hash, and FFI panic regression tests. Item 12 constrains all docs and model text. No AGENTS.md rule change is proposed; any discovered conflict must be raised before editing it.

**ADR impact: required.** Choosing Pydantic AI, exposing new core/FFI/public result and definition APIs, and adding an optional dependency are material architectural decisions; ADR-0019 will record the guarded toolset, outcome/approval boundary, alternatives, and limitations before apply. Existing ADR-0002/0003/0004/0005/0006/0010/0012/0013/0015/0016 remain controlling. State transitions, retry decisions, durability, hashing, approval-token bytes, permit semantics, MCP error codes, version policy, and wheel matrix are unchanged.

**Primary risks and documentation.** Pydantic can pre-parse or reject malformed tool arguments and can expose only parsed values for some providers; raw-byte strictness must be tested where bytes exist and the limit documented where they do not. Its timeout and retry carriers must not relabel uncertainty. Guarded-agent registration must detect executable bypasses, and deferred results must not become approval authority. Proposal tasks will review and update affected `README.md`, `AGENTS.md` only if a rule conflict is owner-approved, `openspec/project.md`, the relevant OpenSpec specs, adapter/architecture docs, `docs/readiness-assessment.md`, and `docs/validation.md`; the PRD stays frozen. Evidence will be recorded only after tests actually run, without a production-readiness claim.
