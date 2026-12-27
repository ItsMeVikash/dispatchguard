# Planned MCP and audit boundary: system context

This proposed change covers PRD FR-003/007/011/013/016/022. It is planned architecture, not an implemented feature. See the [proposal](../../openspec/changes/fault-ffi-mcp-adapter/proposal.md) and [locked decisions](../../openspec/changes/fault-ffi-mcp-adapter/grill-qa.md).

```mermaid
C4Context
  title DispatchGuard MCP and audit - system context

  Person(developer, "Host developer", "Configures servers, policy and reviewers")
  Person(reviewer, "Authenticated reviewer", "Approves exact contract drift")
  System_Ext(host, "Host agent application", "Supplies trusted identity and invokes tools")
  System(runtime, "DispatchGuard", "Embeddable guarded execution library")
  System_Ext(server, "MCP server", "Remote tool provider over HTTPS")
  System_Ext(sink, "Host audit sink", "Receives redacted events and acknowledges them")

  Rel(developer, host, "Configures trusted server and audit policy")
  Rel(reviewer, host, "Authenticates and reviews drift")
  Rel(host, runtime, "Registers, invokes, reviews and drains", "Python API")
  Rel(runtime, server, "Discovers and invokes after core permit", "Official MCP SDK over HTTPS")
  Rel(runtime, sink, "Delivers encrypted-spool-backed redacted events", "Host callback")
```

The host owns credentials and human authentication. The model cannot choose a server URL, identity, credential, reviewer, or idempotency intent.
