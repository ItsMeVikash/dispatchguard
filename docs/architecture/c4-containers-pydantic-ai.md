# Pydantic AI adapter: containers

This cross-boundary view reflects the [three-platform tested integration](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597) under [ADR-0019](../adr/0019-pydantic-ai-guarded-tool-boundary.md) and the [OpenSpec design](../../openspec/changes/archive/2026-12-30-pydantic-ai-framework-adapter/design.md). Existing Rust, PyO3, Python, callable, and MCP ownership remains as in [project context](../../openspec/project.md). The host-owned approval correlation remains in process memory; only Runtime owns the bound approval token and dispatch decision.

```mermaid
C4Container
  title DispatchGuard Pydantic AI adapter - containers

  System_Ext(host, "Host application", "Trusted context and approval authority")
  Container_Ext(agent, "Pydantic AI agent", "Python", "Model loop and deferred tool calls")
  System_Boundary(dg, "DispatchGuard embedded library") {
    Container(integration, "Guarded toolset", "Python", "Routes parsed calls and maps safe results")
    Container(api, "Runtime API", "Python asyncio", "Admission, deadlines and host surfaces")
    Container(binding, "Native boundary", "PyO3", "Typed results and panic containment")
    Container(core, "Execution core", "Rust", "Validation, policy, certainty, retry and permits")
    ContainerDb(journal, "Journal", "SQLite WAL", "Dispatch, audit and unresolved actions")
    Container(adapters, "Callable and MCP adapters", "Python", "Execute only with a core permit")
  }
  System_Ext(target, "Tool target", "Callable or reviewed MCP server")

  Rel(host, agent, "Starts guarded runs and resumes approval", "Python")
  Rel(agent, integration, "Calls allowlisted tool", "Async toolset hook")
  Rel(integration, api, "Invokes with trusted HostContext", "Async Python")
  Rel(api, binding, "Submits raw validation and execution requests", "PyO3")
  Rel(binding, core, "Calls synchronous core", "Rust")
  Rel(core, journal, "Commits DISPATCHING and guard", "SQLite")
  Rel(api, adapters, "Schedules permitted target execution", "Python")
  Rel(adapters, target, "Calls after permit", "Python or HTTPS")
```

The new toolset neither holds a DispatchPermit nor invokes a target. Disk-touching calls remain off the event loop, and the PyO3 boundary retains typed errors, GIL release, and panic containment. A framework-only parse failure invokes no target.
