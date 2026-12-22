# Planned callable execution limits: components

The components below refine the [container view](c4-containers.md) for the approved Phase 3 design. The Python queue owns waiting and task lifetimes; the Rust lease and final check own dispatch eligibility.

```mermaid
C4Component
  title DispatchGuard callable execution - components

  Container_Ext(host, "Host application", "Python", "Trusted context and call requests")
  Container_Boundary(python, "Python package") {
    Component(runtime, "Runtime API", "Python asyncio", "Invocation lifecycle and deadline")
    Component(preflightPool, "Preflight coordinator", "Python threads", "Bounded native submissions")
    Component(queue, "Admission coordinator", "Python threads and asyncio", "Bounded work-conserving waiting")
    Component(executor, "Callable executor", "Python", "Sync workers and awaitable tasks")
    Component(output, "Output normalizer", "Python", "Bounded UTF-8 JSON encoding")
  }
  Container_Boundary(native, "Native layer") {
    Component(ffi, "PyO3 bridge", "PyO3", "Typed conversion and panic containment")
    Component(core, "Core runtime", "Rust", "Final policy, leases, state and permits")
  }
  ContainerDb(journal, "Invocation journal", "SQLite", "Dispatch and outcome records")
  Container_Ext(target, "Python callable", "Host Python", "Tool implementation")

  Rel(host, runtime, "Invokes with trusted context")
  Rel(runtime, preflightPool, "Requests bounded preflight")
  Rel(preflightPool, ffi, "Submits validation and policy")
  Rel(runtime, queue, "Waits for execution capacity")
  Rel(queue, ffi, "Acquires bound lease")
  Rel(runtime, ffi, "Requests final core check")
  Rel(ffi, core, "Calls synchronous operations")
  Rel(core, journal, "Commits DISPATCHING before permit")
  Rel(runtime, executor, "Uses committed permit")
  Rel(executor, target, "Executes or awaits")
  Rel(executor, output, "Normalizes definitive value")
  Rel(output, runtime, "Returns value or withheld metadata")
```

The output normalizer passes only withholding metadata through PyO3; raw output remains in Python. Finalization keeps an active lease until any continuing target or encoder worker exits.
