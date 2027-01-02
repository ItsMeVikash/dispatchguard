# DispatchGuard

DispatchGuard is an embeddable execution safety layer for AI agent tool calls. The current local build provides a Rust execution core, a trusted ToolContract registry with three JCS-based hashes, a SQLite journal, PyO3 bindings, and a Python callable path for synchronous and awaitable targets through an async host API.

The implemented slice validates strict JSON and registered Draft 2020-12 input schemas, checks a trusted principal allowlist and optional bounded Python policy callback, and supports bound, single-use approvals. It durably records `DISPATCHING` before allowing a callable to start and issues a single-use permit. An ambiguous effectful result stays `UNKNOWN_AFTER_DISPATCH`; an unresolved action blocks the same tenant, tool, and scope until an authorized host resolves it. Audit events contain metadata and HMACs rather than raw arguments or results. See the [schema validation profile](docs/schema-validation.md) and [policy and approval guide](docs/policy-approval.md).

**Status:** the walking-skeleton implementation is complete and its technical Gate D threshold is met. Gates A and B were retired by the project owner; Gates C and E have not been evaluated. Callable deadlines, admission, cancellation, and output limits passed the [three-platform wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/51054892614) for commit `b6ec802`. The official-SDK MCP adapter, encrypted audit spool, durable drift review, and bounded retry path passed the [three-platform full wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490512) and [dedicated fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490490) for commit `863ff9a`. The opt-in Pydantic AI guarded toolset passed the [three-platform wheel matrix for `67b722b`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597), including the optional framework suite and feature-gated panic wheel, and the [fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580836168). Provider-specific integration and Gates C/E remain unevaluated. Do not use this repository for production tool execution.

## Local development

Use Rust 1.100 or newer and normal CPython 3.11 for the current locally verified source build. Python 3.12–3.15 are configured in the new CI matrix but are not support claims until their clean-install cells pass. Create a Python virtual environment, install `maturin>=1.16,<2`, then run `maturin develop`. For an isolated source candidate, run `maturin sdist --out dist` and install the resulting archive into a fresh virtual environment; inspect it with `python tests/benchmarks/check_wheel.py dist/*.tar.gz`. No package is published on PyPI. The host must create and protect a persistent HMAC key file of at least 32 bytes and reuse it with the same key ID for a journal. A key mismatch prevents startup.

```python
import asyncio
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract

runtime = Runtime(Path("journal.sqlite"), "key-1", Path("host-key.bin"), {"ops"})
hashes = runtime.register(
    ToolContract(
        id="lookup", name="Lookup", source_type="PYTHON_CALLABLE",
        source_id="lookup:v1", contract_version="1", owner="host",
        input_schema={"type": "object"}, effect="READ_ONLY",
        failure_semantics="ATOMIC", scope_key_fn_identifier="item:v1",
    ),
    lambda item: {"item": item}, allowed_principals={"alice"},
    scope_key=lambda arguments: str(arguments["item"]),
)
result = asyncio.run(runtime.invoke(
    "lookup", {"item": "abc"},
    HostContext("alice", "agent", "tenant", correlation_id="request-123")
))
print(result.state, result.outcome_certainty, result.audit_event_id)
print(hashes.server_structural_hash)
```

`HostContext`, registration, and the scope function must come from trusted host code. The optional correlation ID reaches host policy callbacks but grants no identity or approval authority. The `outcome_certainty`, `evidence`, `error`, and `audit_event_id` fields are described in the [public result contract](docs/public-result-contract.md); an audit ID does not prove external delivery. A custom scope function requires a stable developer-assigned identifier in the contract. The three hashes describe structural, semantic, and local contract fields; they do not validate server behavior. Do not derive trusted fields from model text. A local cancellation does not stop a remote effect performed by the callable.

The [callable limits guide](docs/callable-limits.md) describes finite per-runtime capacities and deadlines, optional trusted `HostContext.deadline`, and output withholding. Returned Python objects must encode as strict JSON to be exposed. A completed callable can return `SUCCEEDED` with `output_withheld=True` and no value when output exceeds the cap or cannot be encoded; this preserves the execution outcome. Expiry or caller cancellation after dispatch keeps `unknown=True` and can leave an unresolved effectful action. A local cancellation cannot roll back an effect already performed by a callable.

See [the PRD](docs/PRD.md), [validation record](docs/validation.md), [readiness assessment](docs/readiness-assessment.md), [dependency policy](docs/dependencies.md), [release candidate procedure](docs/release-candidates.md), and [ADRs](docs/adr/README.md) for requirements and decisions. The [5×3 clean-install and candidate attestation rerun for `9f8d81a`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/53130783682), [quality run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/53130783792), and [fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/53130783699) passed. The repository contains an Apache-2.0 `LICENSE` and SPDX package metadata. The PyPI pending-publisher identity and GitHub `pypi` reviewer environment were verified from owner-provided settings on 2027-01-02. Complete human dependency-license review, protected release-tag evidence, and Gate C/E participant evidence remain open; no wheel has been published and the project is not ready for production tool execution.

The [MCP adapter evidence table](docs/adapters/mcp.md) documents the currently tested transport classification, trusted registration, review pins, and remaining validation limits. It is not a production support claim.

For local MCP integration, install `dispatchguard[mcp]` and pass trusted `McpServerConfig` to `await runtime.register_mcp_server(config)`. A host reviewer inspects `runtime.observed_mcp_pin(tool_id)` and creates the exact durable pin with `await runtime.review(tool_id, reviewer_context, expected_pin, observed_pin)` before dispatch. `await runtime.diff(tool_id, tenant_id)` reports redacted drift. See [the adapter guide](docs/adapters/mcp.md) for transport, credential, policy, and retry boundaries.

For a guarded Pydantic AI agent, install `dispatchguard[pydantic-ai]` and register each callable or reviewed MCP tool with Runtime first. The host supplies an authenticated context callback and a configured Pydantic model:

```python
from dispatchguard import HostContext
from dispatchguard.integrations.pydantic_ai import GuardedAgent

async def run_guarded(runtime, model, authenticated_session):
    agent = await GuardedAgent.create(
        runtime, ["lookup"],
        lambda: HostContext(authenticated_session.principal_id, "agent",
                            authenticated_session.tenant_id),
        model,
    )
    return await agent.run("Look up item abc")
```

The wrapper admits only its allowlisted toolset, validates raw tool JSON when Pydantic supplies it, and sends every executable parsed call through `Runtime.invoke`. Ambiguous outcomes reach the model as redacted structured results with explicit uncertainty; an unresolved effectful action remains guarded even if the model asks again. Pydantic may reject malformed syntax before the hook, and providers that supply only parsed dicts cannot have their original JSON bytes checked. Approval waits use host-authenticated `Runtime.resume`, and cancellation does not stop a possible downstream effect. See the [Pydantic AI adapter guide](docs/adapters/pydantic-ai.md) for deferral, limits, and current evidence.

The host audit sink calls `await runtime.drain_audit(tenant_id)`, delivers each redacted event durably, and then calls `await runtime.ack_audit(tenant_id, event_ids)`. `await runtime.audit_health()` reports spool capacity and degraded delivery. Restart requires the same root key and key ID; key rotation is not implemented. See [the audit guide](docs/audit.md).

The [threat model](docs/threat-model.md) and [benchmark evidence record](docs/benchmarks/README.md) describe current boundaries and local measurements. A feature-gated local check probe measured the PRD §15.3 ceiling on one reference Mac; the selected callable, framework, and loopback MCP latency lanes have raw records. The [current-binary wheel matrix](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52762542194) and [fault campaign](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52762542139) passed for `e9d89bf`. Comparator feature parity, cross-platform performance, external provider behavior, and release gates remain open. These results do not establish production readiness.

Verify each downloaded wheel or sdist with `gh attestation verify PATH -R ItsMeVikash/dispatchguard --signer-workflow ItsMeVikash/dispatchguard/.github/workflows/wheels.yml`, then verify its SPDX predicate with `--predicate-type https://spdx.dev/Document/v2.3`. Match the file SHA-256 to its shipped SPDX view and the pinned source commit as described in the [release procedure](docs/release-candidates.md). The `641a0b9` run completed this path for all four candidates; that does not satisfy the separate human license or release-evidence gates.
