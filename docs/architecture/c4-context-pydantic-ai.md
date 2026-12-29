# Pydantic AI adapter: system context

This view covers the local FR-015/FR-007 implementation under [ADR-0019](../adr/0019-pydantic-ai-guarded-tool-boundary.md). Provider-free tests in the [three-platform wheel run for `67b722b`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597) cover the depicted guarded path; external provider and integration evidence remain open.

```mermaid
C4Context
  title DispatchGuard Pydantic AI adapter - system context

  Person(developer, "Host developer", "Registers tools and trusted identity")
  Person(approver, "Authenticated approver", "Authorizes a pending invocation")
  System_Ext(host, "Host application", "Owns agent, identity and approval flow")
  System_Ext(model, "Model provider", "Requests tool calls through Pydantic AI")
  System(runtime, "DispatchGuard", "Guards tool execution and replay")
  System_Ext(target, "Tool target", "Callable or reviewed MCP server")

  Rel(developer, host, "Configures contracts and guarded agent")
  Rel(approver, host, "Authenticates and answers pending request")
  Rel(host, model, "Runs guarded Pydantic agent")
  Rel(model, host, "Requests a tool call")
  Rel(host, runtime, "Invokes or resumes with trusted context", "Python API")
  Rel(runtime, target, "Dispatches only after durable permit", "Callable or official MCP SDK")
```

Pydantic's deferred approval signal is a run-control mechanism. Only the trusted host and DispatchGuard's bound token authorize resumption. The model can request another call, but the durable unresolved-action guard blocks ambiguous effectful replay.
