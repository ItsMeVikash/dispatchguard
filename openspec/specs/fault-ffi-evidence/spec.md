# Fault Ffi Evidence

## Purpose

Specify repeatable fault, panic, kill-recovery, and cross-platform conformance evidence.

## Requirements

### Requirement: Callable and core fault campaign precedes MCP implementation
The project SHALL run a reproducible PRD §15.1 callable/core campaign covering process kill at every journal step, deterministic disk/lock/audit failures, FFI panic before and after dispatch, many-thread/multiple-event-loop stress, and measured 10× overload. It SHALL repair invariant defects before beginning MCP adapter implementation. The dedicated gate SHALL include at least 10,000 panic/fuzz cases and all kill steps; normal Linux, macOS, and Windows wheel jobs SHALL retain a bounded smoke suite.

#### Scenario: Process dies after dispatch commit
- **GIVEN** an effectful callable has durable `DISPATCHING`
- **WHEN** the process is killed before finalization and restarted
- **THEN** recovery reports `UNKNOWN_AFTER_DISPATCH` with `unknown=true` and blocks a matching call

#### Scenario: Panic occurs before dispatch
- **GIVEN** an injected native panic before `DISPATCHING`
- **WHEN** an invocation crosses the PyO3 boundary
- **THEN** the host process survives, a typed redacted error is returned, and target invocation count is zero

#### Scenario: Panic occurs after dispatch
- **GIVEN** an injected native panic after durable `DISPATCHING`
- **WHEN** the call crosses the PyO3 boundary
- **THEN** the host process survives and the result is unknown with replay blocked

#### Scenario: Tenfold overload
- **GIVEN** all configured active and waiting capacity is occupied
- **WHEN** ten times the admitted call volume arrives concurrently
- **THEN** excess calls receive redacted `OVERLOADED` before dispatch and their target invocation count is zero

#### Scenario: Journal is locked before dispatch
- **GIVEN** SQLite refuses the pre-dispatch transaction because the journal is locked
- **WHEN** an effectful tool asks for a permit
- **THEN** no target call occurs and the runtime does not claim that dispatch succeeded

### Requirement: MCP fault and conformance suite covers both protocol paths
The official-SDK adapter SHALL run the shared fault/conformance suite against 2026-07-28 stateless and negotiated legacy paths. The suite SHALL cover endpoint/redirect/credential canaries, pre-byte versus post-byte failure, stream cut, protocol rejection, `isError`, input-required, drift, idempotency, retries, audit failure, deadlines, cancellation, capacity, and output caps. Each evidence-table row SHALL have an executable test.

#### Scenario: Legacy connection dies after possible write
- **GIVEN** a legacy server accepted a tool request
- **WHEN** its session connection closes before a final response
- **THEN** the result is unknown and an effectful new invocation is guard-blocked

#### Scenario: Invalid or awaiting call never enters transport
- **GIVEN** a schema-invalid, denied, awaiting-approval, or guard-blocked MCP call
- **WHEN** the host requests invocation
- **THEN** the MCP tool invocation count is zero for each case

#### Scenario: Cross-platform evidence remains green
- **GIVEN** the full dedicated campaign has completed
- **WHEN** minimum and latest supported SDK versions and three wheel platforms run their gates
- **THEN** the recorded results show all required conformance and smoke cases passing before archive
