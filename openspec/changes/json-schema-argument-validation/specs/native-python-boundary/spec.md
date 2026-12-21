## MODIFIED Requirements

### Requirement: Native errors and panics do not escape unsafely

The binding SHALL map programmer and operational core errors to stable Python exception classes and codes without exposing raw arguments or results. Ordinary invalid invocations, including schema mismatch and unknown tool, SHALL instead return a core-issued `REJECTED_INVALID` result with stable redacted reason `INVALID_INVOCATION`. PyO3 SHALL only convert that result; it SHALL NOT implement schema, state, or retry semantics. Every native entry point SHALL contain Rust panics. A panic before `DISPATCHING` SHALL fail closed; a panic after `DISPATCHING` SHALL preserve an unknown effectful outcome. The host process SHALL not abort. Native validation SHALL release the GIL, and Python's async-facing API SHALL schedule that work off the event loop.

#### Scenario: Panic before durable dispatch
- **WHEN** a panic is injected before `DISPATCHING` is committed
- **THEN** Python receives a typed error, the target invocation count is zero, and the host process remains alive

#### Scenario: Panic after durable dispatch
- **WHEN** a panic is injected after `DISPATCHING` is committed for an effectful call
- **THEN** Python receives an explicit unknown outcome, unsafe retry is denied, and the host process remains alive

#### Scenario: Core operational error crosses the binding
- **WHEN** a journal or other operational core error prevents an invocation
- **THEN** Python receives a stable typed exception code without raw argument or result content

#### Scenario: Schema mismatch crosses the binding
- **WHEN** the core rejects a callable invocation because its arguments violate the registered schema
- **THEN** Python receives a redacted `REJECTED_INVALID` result and the callable invocation count is zero

#### Scenario: Validation does not hold the event loop
- **WHEN** a registered schema requires native argument validation from the async-facing API
- **THEN** validation runs without holding the GIL or blocking the event loop
