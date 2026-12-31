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

### Requirement: MCP evidence crosses the binding as typed redacted data
The PyO3 binding SHALL pass only typed transport evidence, trusted IDs, bounded redacted metadata, and result flags into the Rust core. It SHALL release the GIL for disk I/O, encryption, hashing, and large validation. Python SHALL run disk-touching native calls off the event loop. Rust SHALL own state, retry, drift, audit, and permit decisions. Panics SHALL be contained before and after `DISPATCHING` with typed redacted outcomes.

#### Scenario: SDK raises an exception with secret text
- **GIVEN** a transport exception includes a canary credential
- **WHEN** the adapter reports the failure through PyO3
- **THEN** the core receives a typed evidence code and no canary reaches logs, audit, journal, or returned error

#### Scenario: Native disk call is slow
- **GIVEN** a durable audit/dispatch commit is delayed
- **WHEN** Python invokes the binding from an asyncio runtime
- **THEN** unrelated event-loop work remains schedulable and no GIL is held across the commit

#### Scenario: Panic after possible dispatch
- **GIVEN** a native panic after an MCP attempt entered durable `DISPATCHING`
- **WHEN** the binding catches it
- **THEN** the process survives and the invocation remains unknown with the guard active

### Requirement: Transport and output limits do not change certainty
The Python adapter SHALL enforce the original absolute deadline, bounded admission, finite streaming wire-response byte cap, and separate model-output cap. Cancellation or timeout after possible request write SHALL never claim remote rollback or proven failure. A complete confirmed response above only the model-output cap SHALL preserve `SUCCEEDED` with output withheld; a wire-capped incomplete or cut response SHALL remain unknown.

#### Scenario: Caller cancels after request write
- **GIVEN** an effectful MCP request may have reached the server
- **WHEN** its caller cancels
- **THEN** the result preserves post-dispatch uncertainty and a new matching call is guard-blocked

#### Scenario: Deadline expires before dispatch
- **GIVEN** an MCP call still waits for credential work or admission
- **WHEN** its absolute deadline expires before `DISPATCHING`
- **THEN** it returns a redacted pre-dispatch deadline result and the MCP target invocation count is zero

#### Scenario: Caller cancels before dispatch
- **GIVEN** an MCP call still waits in the bounded queue
- **WHEN** its caller cancels before a permit exists
- **THEN** it returns `CANCELLED_PRE_DISPATCH` and the MCP target invocation count is zero

#### Scenario: Queue fills before dispatch
- **GIVEN** global or per-tool admission and waiting capacity are exhausted
- **WHEN** another MCP call arrives
- **THEN** it receives redacted `OVERLOADED` before dispatch and the MCP target invocation count is zero

#### Scenario: Response exceeds model output cap
- **GIVEN** a complete MCP response remains within the wire cap but exceeds the model output cap
- **WHEN** the adapter returns a result
- **THEN** no truncated raw content is exposed and the confirmed execution state remains `SUCCEEDED`

#### Scenario: Deadline expires after possible write
- **GIVEN** an effectful MCP request may have reached the server
- **WHEN** its absolute deadline expires before a definitive response
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with `unknown=true` and the unresolved-action guard remains active

### Requirement: Framework certainty metadata crosses the thin native boundary

The Rust core SHALL compute `effect_uncertain`, `do_not_retry`, and fixed redacted `model_message` for each invocation result. PyO3 and the public Python `InvocationResult` SHALL expose these values without recomputing effect, state, or retry semantics. A missing unresolved-record ID SHALL NOT make an uncertain effect appear certain. The binding SHALL map errors to stable redacted Python types, contain panics, release the GIL for large validation or journal work, and keep disk I/O off the asyncio event loop.

#### Scenario: Uncertain reported failure lacks a record ID
- **WHEN** a guarded effectful `FAILED_REPORTED` result has uncertain effect but its unresolved-record lookup fails
- **THEN** Python still receives `effect_uncertain=true` and `do_not_retry=true`

#### Scenario: Native validation handles a large raw argument
- **WHEN** a framework hook submits bounded raw JSON for strict validation
- **THEN** PyO3 releases the GIL for the native check and returns a typed redacted rejection before dispatch if invalid

#### Scenario: Disk work follows framework invocation
- **WHEN** a guarded async invocation needs a journal commit
- **THEN** it commits without holding the GIL or blocking the event loop

#### Scenario: Panic timing is preserved
- **WHEN** a native panic is injected before or after durable `DISPATCHING`
- **THEN** the host survives, pre-dispatch fails closed, and post-dispatch remains unknown

### Requirement: Public context and result fields cross a thin native boundary

PyO3 SHALL carry optional trusted `correlation_id` into the core and carry core-owned `outcome_certainty`, redacted `evidence`, normalized `error`, and `audit_event_id` to Python without deriving state, effect, error, or retry semantics. Native disk operations SHALL remain off the asyncio event loop with the GIL released. Large native validation SHALL release the GIL. The existing typed exception mapping and panic boundary SHALL remain intact, with pre-dispatch faults failing closed and possible post-dispatch faults preserving unknown outcomes.

#### Scenario: Context reaches trusted callback without persistence
- **WHEN** the host invokes a tool with a correlation ID
- **THEN** the trusted policy callback receives it through the native boundary and no audit or journal record contains it

#### Scenario: Native result fields match the core
- **WHEN** Rust returns a result with certainty, evidence, error, and audit ID
- **THEN** Python exposes the same values without converting an unknown or uncertain reported outcome into confirmed failure

#### Scenario: Native commit leaves the event loop responsive
- **WHEN** a journal-touching native call is delayed
- **THEN** Python's event loop remains responsive and the native call does not hold the GIL across the commit

#### Scenario: Large raw validation releases the GIL
- **WHEN** a framework hook submits a bounded large raw JSON input
- **THEN** native validation releases the GIL and rejects malformed input before target dispatch

#### Scenario: Panic before dispatch fails closed
- **WHEN** a native panic is injected before durable `DISPATCHING`
- **THEN** Python receives a typed redacted error and the target invocation count is zero

#### Scenario: Panic after possible dispatch stays unknown
- **WHEN** a native panic is injected after durable `DISPATCHING`
- **THEN** the result preserves `UNKNOWN` certainty and the unresolved-action guard blocks a new matching call

#### Scenario: Native error text stays redacted
- **GIVEN** arguments, headers, target errors, and outputs contain canary secrets
- **WHEN** a result or typed error crosses PyO3
- **THEN** no canary appears in returned error fields, logs, audit events, or journal rows
