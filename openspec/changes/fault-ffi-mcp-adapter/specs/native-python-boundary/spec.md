## ADDED Requirements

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
