# MCP and audit boundary: containers

This is the cross-boundary design for [ADR-0015](../adr/0015-trusted-official-sdk-mcp-transport.md), [ADR-0016](../adr/0016-core-authorized-mcp-retry-idempotency.md), [ADR-0017](../adr/0017-durable-tenant-scoped-mcp-contract-review.md), and [ADR-0018](../adr/0018-atomic-encrypted-audit-delivery.md). This design is implemented in the development slice; production release gates remain open.

```mermaid
C4Container
  title DispatchGuard MCP and audit - containers

  System_Ext(host, "Host application", "Trusted context, configuration and reviewers")
  System_Boundary(dg, "DispatchGuard embedded library") {
    Container(api, "Python API and admission", "Python 3.11 asyncio", "Deadlines, host surfaces and bounded workers")
    Container(adapter, "MCP adapter", "Official MCP Python SDK v2", "Discovery, transport evidence and bounded response")
    Container(binding, "Native boundary", "PyO3", "Typed evidence, GIL release and panic containment")
    Container(core, "Execution core", "Rust 1.100", "Policy, drift, retry, audit and permits")
    ContainerDb(journal, "Journal and encrypted audit spool", "SQLite WAL", "Attempts, pins, guard and redacted events")
  }
  Container_Ext(server, "MCP server", "HTTPS", "Remote tool provider")
  Container_Ext(sink, "Host audit sink", "Host integration", "Accepts redacted events durably")

  Rel(host, api, "Registers and invokes", "Python")
  Rel(api, binding, "Submits trusted context and evidence", "PyO3")
  Rel(binding, core, "Calls synchronous core", "Rust")
  Rel(core, journal, "Commits audit and dispatch atomically", "SQLite")
  Rel(api, adapter, "Schedules discovery and authorized calls", "Python")
  Rel(adapter, server, "Sends permitted tool requests", "HTTPS")
  Rel(api, sink, "Drains redacted events and receives acknowledgments", "Python")
```

The Rust core never imports Python or the MCP SDK. Discovery does not issue a tool-call permit. Each tool attempt needs a fresh durable journal record and single-use permit before the adapter writes its first request byte.
