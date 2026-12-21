# Argument validation component boundary

This C4 component view shows the proposed FR-004 path inside one host process. DispatchGuard is an embedded library; its Rust crates are components of that process, not separate deployed services. The [OpenSpec design](../../openspec/changes/archive/2026-12-21-json-schema-argument-validation/design.md) defines behavior.

```mermaid
C4Component
  title FR-004 argument validation inside the host process

  Person(host, "Trusted host", "Registers contracts and supplies identity")
  System_Ext(tool, "Python tool", "Callable that may have effects")

  Container_Boundary(process, "Host process") {
    Component(api, "Python Runtime API", "Python", "Serializes arguments and invokes trusted scope callback")
    Component(binding, "Native binding", "PyO3", "Converts bytes and results; releases GIL")
    Component(registry, "Contract registry", "Rust core", "Holds trusted contracts and compiled validators")
    Component(validation, "Schema validation", "Rust core", "Checks Draft 2020-12 and argument limits")
    Component(dispatch, "Dispatch control", "Rust core", "Runs policy and guard; issues permits")
    Component(adapter, "Callable adapter", "Python", "Invokes target only with permit")
    ComponentDb(journal, "SQLite journal", "SQLite", "Durable DISPATCHING and outcomes")
  }

  Rel(host, api, "Registers contracts and invokes tools")
  Rel(api, binding, "Passes strict JSON bytes and trusted context")
  Rel(binding, registry, "Registers validated contract")
  Rel(binding, validation, "Requests tool-aware argument check")
  Rel(validation, registry, "Uses compiled input validator")
  Rel(validation, dispatch, "Passes valid invocation")
  Rel(dispatch, journal, "Commits DISPATCHING before permit")
  Rel(dispatch, adapter, "Issues single-use permit")
  Rel(adapter, tool, "Calls after permit")
```

Rejected input returns from the Rust validation component through PyO3 as a redacted `REJECTED_INVALID` result. It never reaches dispatch control, the adapter, or a SQLite dispatch row.
