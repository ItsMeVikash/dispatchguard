# Planned callable execution limits: system context

This is the planned FR-002/008/009/010 boundary for the `python-callable-execution-limits` change, not a claim that those limits are implemented. See the [proposal](../../openspec/changes/python-callable-execution-limits/proposal.md) and [ADR-0013](../adr/0013-two-phase-callable-admission-and-deadline.md).

```mermaid
C4Context
  title DispatchGuard callable execution - system context

  Person(developer, "Host developer", "Registers trusted contracts and limits")
  System_Ext(host, "Host agent application", "Supplies trusted identity, policy and call requests")
  System(runtime, "DispatchGuard", "Embeddable execution safety library")
  System_Ext(target, "Python callable", "Host-owned sync or async tool code")

  Rel(developer, host, "Configures contracts and execution limits")
  Rel(host, runtime, "Invokes guarded tools", "Python API")
  Rel(runtime, target, "Calls after durable permit", "Python")
  Rel(runtime, host, "Returns typed outcomes and redacted audit metadata", "Python API")
```

The host authenticates identity and approvers. DispatchGuard does not sandbox host Python code or stop a running synchronous callable when its caller cancels.
