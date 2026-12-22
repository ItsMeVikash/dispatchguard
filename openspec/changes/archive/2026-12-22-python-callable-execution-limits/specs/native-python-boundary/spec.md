## ADDED Requirements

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
