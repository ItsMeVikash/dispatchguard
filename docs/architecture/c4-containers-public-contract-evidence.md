# Public contract and benchmark evidence: containers

This boundary follows [ADR-0020](../adr/0020-public-invocation-result-and-context-contract.md) and the [archived OpenSpec design](../../openspec/changes/archive/2026-12-30-public-contract-release-evidence/design.md). Rust remains the source of execution certainty; benchmark helpers are test-only.

```mermaid
C4Container
  title DispatchGuard public contract and release evidence - containers

  System_Ext(host, "Host application", "Trusted identity and approval authority")
  System_Boundary(dispatchguard, "DispatchGuard embedded library") {
    Container(api, "Python Runtime API", "Python asyncio", "Accepts HostContext and exposes InvocationResult")
    Container(binding, "Native binding", "PyO3", "Converts trusted context and redacted result fields")
    Container(core, "Execution core", "Rust", "Owns certainty, errors, authorization and permits")
    ContainerDb(journal, "Local journal", "SQLite WAL", "Durable dispatch, audit and unresolved actions")
  }
  Container_Ext(target, "Tool target", "Python or MCP", "Host callable or reviewed MCP server")
  Container(bench, "Benchmark runner", "Test-only Python", "Matched fixtures, raw samples and environment manifest")
  Container_Ext(reference, "Python reference", "Test-only Python", "Non-shipped local baseline")
  Container_Ext(comparators, "External comparators", "Pinned packages and MCPHub", "Supported comparison paths")

  Rel(host, api, "Supplies trusted context and receives host result", "Python")
  Rel(api, binding, "Passes context and receives typed result", "PyO3")
  Rel(binding, core, "Calls synchronous core and converts fields", "Rust")
  Rel(core, journal, "Commits dispatch and audit", "SQLite")
  Rel(api, target, "Calls after core permit", "Python or HTTPS")
  Rel(bench, api, "Measures guarded invocation", "Python")
  Rel(bench, reference, "Measures reference fixture", "Python")
  Rel(bench, comparators, "Measures supported matched paths", "Local process or loopback")
  Rel(bench, target, "Drives deterministic fault fixture", "Python or loopback")
```

The new result fields travel from core through PyO3 to the host. They do not enter the Pydantic model-visible mapping. The reference baseline and comparator harness are excluded from release wheels.
