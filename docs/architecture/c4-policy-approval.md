# FR-005 policy and approval boundary

This C4 view describes the approved [FR-005 proposal](../../openspec/changes/archive/2026-12-21-trusted-policy-approval-binding/proposal.md) and [ADRs 0011–0012](../adr/README.md). DispatchGuard is embedded in the host process; these containers describe code ownership, not separate deployed services.

```mermaid
C4Context
  title Policy and approval context
  Person(operator, "Approver", "Authenticated by the host application")
  System_Ext(host, "Host application", "Supplies trusted identity, contracts, policy callback, and approver authentication")
  System(guard, "DispatchGuard", "Validates, authorizes, journals, and permits tool calls")
  System_Ext(tool, "Callable tool", "Runs only after a core permit")
  Rel(host, guard, "Registers and invokes tools; resumes approved requests")
  Rel(operator, host, "Approves a pending request")
  Rel(guard, tool, "Permits dispatch after durable authorization")
```

```mermaid
C4Container
  title Embedded approval containers
  Person(operator, "Approver", "Authenticated human")
  System_Ext(host, "Host application", "Trusted policy and approval authority")
  System_Boundary(dispatchguard, "DispatchGuard in the host process") {
    Container(py, "Python API", "Python 3.11+", "Schedules invocation, callback, and resume")
    Container(ffi, "PyO3 binding", "Rust/PyO3", "Converts typed data and runs bounded callback workers")
    Container(core, "Rust core", "Rust 1.100+", "Owns policy decision, token binding, states, guard, and permits")
    ContainerDb(sqlite, "SQLite journal", "SQLite", "Durable dispatch and single-use nonce ledger")
  }
  System_Ext(target, "Callable target", "Python", "Tool behavior")
  Rel(host, py, "Supplies trusted context and authenticates approver")
  Rel(operator, host, "Approves request")
  Rel(py, ffi, "Native calls and callback transport")
  Rel(ffi, core, "Policy interface and typed results")
  Rel(core, sqlite, "Atomic nonce use and DISPATCHING")
  Rel(py, target, "Calls only with core permit")
```

```mermaid
C4Component
  title Core authorization and approval components
  Container(py, "Python API", "Python", "Public invoke and resume")
  Container(ffi, "PyO3 callback bridge", "PyO3", "Bounded workers and GIL boundary")
  Container_Boundary(core, "dispatchguard-core") {
    Component(policy, "Policy evaluator", "Rust", "Allowlist ceiling and typed decisions")
    Component(approval, "Approval manager", "Rust", "Pending bindings, token sign and verify")
    Component(state, "State machine", "Rust", "Awaiting, expired, denied, and dispatch transitions")
    Component(journal, "Journal", "Rust/SQLite", "Guard check and atomic nonce/dispatch write")
    Component(permit, "Dispatch permit", "Rust", "Single-use dispatch gate")
  }
  Rel(py, ffi, "Schedules policy and approval calls")
  Rel(ffi, policy, "Implements synchronous callback interface")
  Rel(policy, approval, "Requires approval")
  Rel(approval, state, "Transitions pending request")
  Rel(approval, journal, "Commits nonce and dispatch")
  Rel(journal, permit, "Issues after durable commit")
```

The core owns all state and token semantics. PyO3 may invoke the trusted Python callback but cannot issue permits or reinterpret a decision. A callback that outlives its timeout cannot dispatch. The journal never stores raw arguments, token text, or credentials.
