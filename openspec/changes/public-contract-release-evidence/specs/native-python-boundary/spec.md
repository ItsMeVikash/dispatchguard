## ADDED Requirements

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
