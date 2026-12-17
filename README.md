# dispatchguard

**A framework-neutral execution contract for AI agent tool calls.**
Keep your agent framework, MCP servers, APIs, and Python functions. Add one execution boundary for
policy, outcome certainty, replay safety, contract integrity, and audit.

> **Status: pre-alpha, design stage.** The API below is illustrative and will change. The product
> hypothesis has not yet been validated with users (see [docs/PRD.md](docs/PRD.md), section 19).
> Do not use in production.

## Why

When an agent calls a tool and the connection drops, your application often cannot tell whether the
action happened. Retrying can send a second refund. Frameworks tend to collapse timeouts, validation
errors, transport failures, and remote errors into one generic exception, and the model itself may
call the tool again with reworded arguments.

dispatchguard makes these questions explicit on every call:

- Who is invoking the tool, and was that authorized by **trusted application code**?
- Which reviewed tool contract is being called, and has it changed?
- Is the action read-only or effectful?
- Was the request dispatched? Is the outcome **confirmed or unknown**?
- Is a retry safe, at both the transport level and the model level?
- What is recorded for audit, without leaking secrets?

## Core ideas

| Idea | What it means |
|---|---|
| **Unknown is not failure** | `UNKNOWN_AFTER_DISPATCH` is a first-class state and is never silently turned into a failure. |
| **Journal before dispatch** | A durable `DISPATCHING` record is written before the first byte is sent, so a crash cannot erase an in-flight call. |
| **Unresolved-action guard** | After an unknown outcome on an effectful tool, replays in the same scope are blocked until a human or reconciler calls `resolve()`. This holds even if the model rewords its arguments. |
| **Trusted contracts** | Effect class, failure semantics, and idempotency come from your code, never from model output or MCP annotations. |
| **Drift detection** | Three canonical hashes (server structure, server semantics, local contract) with explicit policies. Description changes need review by default. |
| **Bound approvals** | Single-use approval tokens bound to the exact invocation, arguments, contract hashes, and policy version. |

## Architecture

```
Host agent / framework -> Python API (asyncio) -> Adapters (Python callable | MCP | later HTTP)
                                   |  DispatchPermit
                       ======= PyO3 boundary =======
                           Rust core (no unsafe):
        registry, validation, JCS hashing, guard, policy, approval, state machine, SQLite journal, audit
```

The core is written in Rust and shipped to Python as a native extension. The MCP adapter uses the official
MCP Python SDK and targets the stateless 2026-07-28 revision, with documented fallback for older servers.

## Illustrative usage

```python
from dispatchguard import (Runtime, ToolContract, InvocationContext, Effect,
                           FailureSemantics, RetryPolicy, SQLiteJournal)

runtime = Runtime(journal=SQLiteJournal("dispatchguard.db"), strict=True)

runtime.register(
    contract=ToolContract(
        id="billing.refund",
        effect=Effect.WRITE,
        failure_semantics=FailureSemantics.UNKNOWN,
        input_schema=refund_schema,
        retry_policy=RetryPolicy.NEVER_AFTER_UNKNOWN,
        scope_key_fn=lambda a: a["invoice_id"],
    ),
    executor=billing_client.refund,
)

result = await runtime.invoke(
    tool_id="billing.refund",
    arguments={"invoice_id": "inv_123", "amount": 2500},
    context=InvocationContext(principal_id="user_42", agent_id="support_agent",
                              tenant_id="tenant_a", intent_id="run7:step3"),
)

if result.state == "UNKNOWN_AFTER_DISPATCH":
    # result.do_not_retry is True; further refunds for inv_123 are blocked until resolved
    runtime.resolve(result.unresolved_record_id, "NOT_APPLIED", actor="ops_17")
```

## What it is not

Not an agent framework, LLM router, workflow engine, API gateway, MCP marketplace, container sandbox,
OAuth client, or authorization provider. It does **not** provide exactly-once execution, remote rollback on
cancellation, multi-replica deduplication (v1 is single-process with a local journal), or protection against
prompt injection. A contract fingerprint detects definition changes; it does not prove a server is trustworthy.
Downstream services remain responsible for their own authorization and idempotency.

## Repository layout

```
crates/dispatchguard-core/   Rust core
crates/dispatchguard-py/     PyO3 bindings (module dispatchguard._native)
python/dispatchguard/        Python API and adapters
reference/                   Pure-Python reference implementation (test vectors and baseline only)
tests/                       unit, integration, security, fault_injection, conformance, ffi, benchmarks
docs/                        PRD, threat model, state machine, adapter evidence tables
```

## Development

Requirements: a current stable Rust toolchain, Python (minimum version set by the official `mcp` SDK),
and [maturin](https://www.maturin.rs/).

```bash
python -m venv .venv && source .venv/bin/activate
pip install maturin pytest ruff mypy
maturin develop                                   # build the extension into the venv
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pytest -q
```

Contributors and AI coding agents: read [AGENTS.md](AGENTS.md) first. It lists the invariants that every
change must preserve.

## Roadmap

1. Walking skeleton: state machine, SQLite journal, bindings, one Python tool, wheels in CI.
2. Contracts, canonical hashing, cross-language vectors.
3. Policy, approvals, unresolved-action guard.
4. Python adapter with deadlines, cancellation, limits.
5. Fault-injection and FFI test suites.
6. MCP adapter (2026-07-28 stateless HTTP).
7. One framework adapter.
8. Packaging, docs, benchmarks.

Later (not v1): fixed HTTP adapter, MCP multi round-trip and Tasks reconciliation, shared journal backends,
standalone service, Node and Go bindings.

## License

Apache-2.0 (candidate). See [LICENSE](LICENSE).
