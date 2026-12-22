# Native Python boundary

## Purpose

Specify the walking-skeleton Python callable path and its native error and panic boundary.

## Requirements

### Requirement: Python callable execution crosses a thin native boundary
The Python layer SHALL serialize arguments once as strict JSON bytes and pass them through thin PyO3 bindings. The Rust core SHALL own validation, policy decisions, approval binding, state, retry, guard, permit, and journal semantics. A trusted Python policy callback SHALL receive only core-validated arguments and trusted host context through a bounded PyO3 bridge; neither Python nor PyO3 SHALL mint a permit. Native disk operations SHALL release the GIL and SHALL run off the asyncio event loop if called by an async-facing API.

#### Scenario: Valid synchronous callable completes
- **WHEN** an authorized synchronous callable returns a definitive result
- **THEN** the invocation reports `SUCCEEDED` through the Python API

#### Scenario: Invalid numeric or duplicate-key JSON is rejected
- **WHEN** arguments contain NaN, Infinity, duplicate keys, or an integer beyond the IEEE-754 safe range that was not supplied as a string
- **THEN** the request is rejected before dispatch and the callable invocation count is zero

#### Scenario: Journal commit runs through an async-facing API
- **WHEN** an async-facing host call requires a durable journal commit
- **THEN** the commit occurs without holding the GIL or blocking the event loop

#### Scenario: Policy callback receives validated input
- **WHEN** a callable invocation passes schema validation and is within the trusted allowlist
- **THEN** the callback receives validated arguments and trusted context before any target invocation

#### Scenario: Policy callback waits without blocking the event loop
- **WHEN** a policy callback requires native waiting or a journal write follows its decision
- **THEN** the async-facing API remains responsive and the GIL is not held across native waiting or durable commit

### Requirement: Native errors and panics do not escape unsafely

The binding SHALL map programmer and operational core errors to stable Python exception classes and codes without exposing raw arguments or results. Ordinary invalid invocations, including schema mismatch and unknown tool, SHALL instead return a core-issued `REJECTED_INVALID` result with stable redacted reason `INVALID_INVOCATION`. PyO3 SHALL only convert that result; it SHALL NOT implement schema, state, or retry semantics. Ordinary allowlist, policy, guard, and invalid-approval denials SHALL return redacted typed results; callback failures, timeouts, and saturation SHALL deny. Every native entry point SHALL contain Rust panics. A panic before `DISPATCHING` SHALL fail closed; a panic after `DISPATCHING` SHALL preserve an unknown effectful outcome. The host process SHALL not abort. Native validation SHALL release the GIL, and Python's async-facing API SHALL schedule that work off the event loop.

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

#### Scenario: Callback exception is redacted
- **WHEN** a trusted Python policy callback raises an error containing a canary
- **THEN** the caller receives redacted `DENIED`, the canary is absent from runtime-owned audit, journal, log, and error surfaces, and the target invocation count is zero

#### Scenario: Callback timeout cannot dispatch later
- **WHEN** a callback returns `ALLOW` after its configured timeout
- **THEN** the invocation remains `DENIED` and the target invocation count is zero

### Requirement: Callable scheduling and output metadata cross a thin native boundary

Python SHALL own thread-safe asynchronous waiting, callable execution, deadlines, and bounded output encoding. The PyO3 layer SHALL carry opaque admission leases, remaining deadline budget, typed outcome evidence, and withholding metadata to the Rust core without reimplementing state or retry semantics. Native calls that may touch disk SHALL run off the event loop and SHALL release the GIL. Native panics SHALL remain contained: before `DISPATCHING`, fail closed; after it, preserve an unknown outcome. Raw callable output SHALL not cross into native audit or journal construction.

#### Scenario: Event loop remains responsive during native commit
- **WHEN** a journal commit or policy check waits while a callable invocation is active
- **THEN** another event-loop task can progress, and no GIL is held across the durable commit

#### Scenario: Output withholding metadata is redacted
- **WHEN** callable output containing a canary is withheld
- **THEN** the core-built result and audit event contain only the withholding flag and stable reason, without the canary

#### Scenario: Panic before dispatch remains contained
- **WHEN** native execution panics before a durable dispatch commit
- **THEN** the host process survives, no target call occurs, and a typed redacted error is returned

#### Scenario: Panic after dispatch remains uncertain
- **WHEN** native execution panics after durable dispatch for an effectful call
- **THEN** the host process survives and the result remains explicitly unknown with replay blocked

#### Scenario: Multiple loops share bounded admission
- **WHEN** Python tasks on separate event loops and threads invoke one runtime concurrently
- **THEN** the native lease count enforces the same per-runtime limits without a data race or lost journal record
