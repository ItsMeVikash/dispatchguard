# DispatchGuard

DispatchGuard is an embeddable execution safety layer for AI agent tool calls. The current **walking skeleton** provides a Rust execution core, a SQLite journal, PyO3 bindings, and one synchronous Python callable path through an async host API.

The implemented slice validates strict JSON, checks a trusted principal allowlist, durably records `DISPATCHING` before allowing a callable to start, and issues a single-use permit. An ambiguous effectful result stays `UNKNOWN_AFTER_DISPATCH`; an unresolved action blocks the same tenant, tool, and scope until an authorized host resolves it. Audit events contain metadata and HMACs rather than raw arguments or results.

**Status:** implementation and validation are in progress. This slice does not yet include contract hashing, approvals, MCP or framework adapters, deadlines, or output limits. Product Gates A and B require external evidence, and Gate D requires passing wheel jobs and measured performance. No gate has been declared passed. Do not use this repository for production tool execution.

## Local development

Use Rust 1.100 or newer and Python 3.11 or newer. Create a Python virtual environment, install `maturin`, then run `maturin develop`. The host must create and protect a persistent HMAC key file of at least 32 bytes and reuse it with the same key ID for a journal. A key mismatch prevents startup.

```python
import asyncio
from pathlib import Path

from dispatchguard import HostContext, Runtime

runtime = Runtime(Path("journal.sqlite"), "key-1", Path("host-key.bin"), {"ops"})
runtime.register(
    "lookup", lambda item: {"item": item}, effect="READ_ONLY",
    failure_semantics="ATOMIC", allowed_principals={"alice"},
    scope_key=lambda arguments: str(arguments["item"]),
)
result = asyncio.run(runtime.invoke(
    "lookup", {"item": "abc"}, HostContext("alice", "agent", "tenant")
))
print(result.state)
```

`HostContext`, registration, and the scope function must come from trusted host code. Do not derive them from model text. A local cancellation does not stop a remote effect performed by the callable.

See [the PRD](docs/PRD.md), [validation record](docs/validation.md), [dependency policy](docs/dependencies.md), and [ADRs](docs/adr/README.md) for requirements and decisions. The current wheel targets are Linux x86_64 manylinux, macOS arm64, and Windows x86_64; each remains unclaimed until its CI clean-install and FFI test job passes. The project has no `LICENSE` file yet and is not ready for open-source release.
