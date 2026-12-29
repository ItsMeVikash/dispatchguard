## ADDED Requirements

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
