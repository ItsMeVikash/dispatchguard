# Planned callable execution limits: containers

This diagram shows the planned library layers for FR-002/008/009/010. It is a design target, not current implementation evidence. See [ADR-0013](../adr/0013-two-phase-callable-admission-and-deadline.md) and [ADR-0014](../adr/0014-bounded-callable-output-withholding.md).

```mermaid
C4Container
  title DispatchGuard callable execution - containers

  System_Ext(host, "Host application", "Trusted context and policy")
  System_Boundary(dispatchguard, "DispatchGuard embedded library") {
    Container(api, "Python API and scheduler", "Python 3.11 asyncio", "Deadlines, bounded waiting and callable lifetime")
    Container(binding, "Native binding", "PyO3", "Typed boundary, GIL release and panic containment")
    Container(core, "Execution core", "Rust 1.100", "Authorization, leases, state, permits and audit metadata")
    ContainerDb(journal, "Invocation journal", "SQLite WAL", "Durable dispatch and unresolved actions")
  }
  Container_Ext(target, "Python callable", "Host Python", "Sync or awaitable tool target")

  Rel(host, api, "Registers and invokes", "Python")
  Rel(api, binding, "Submits preflight, lease, finalization and evidence", "PyO3")
  Rel(binding, core, "Calls synchronous core", "Rust")
  Rel(core, journal, "Commits dispatch and outcomes", "SQLite")
  Rel(api, target, "Invokes after core permit", "Python")
```

Each `Runtime` has its own admission capacity. The SQLite journal is local and does not coordinate limits across runtime instances or processes.
