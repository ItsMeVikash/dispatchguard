# Audit Delivery

## Purpose

Specify redacted, encrypted audit evidence, atomic pre-dispatch recording, and tenant-scoped host delivery.

## Requirements

### Requirement: Redacted audit events are encrypted at rest
The core SHALL construct the PRD §5.6 event fields without raw arguments, results, credentials, headers, approval tokens, or exception text. It SHALL compute a keyed `arguments_hmac` and encrypt pending events with the ADR-0018 v1 XChaCha20-Poly1305 format, a fresh nonce, and authenticated tenant/event/key-ID header. It SHALL reject a restart with pending events under a different key ID.

#### Scenario: Canary data never enters durable evidence
- **GIVEN** canary secrets in arguments, auth headers, server error text, and output
- **WHEN** a call is audited and its encrypted spool and journal are inspected
- **THEN** no canary appears in an audit event, journal row, log, or returned error

#### Scenario: Wrong key resumes a pending spool
- **GIVEN** pending encrypted audit events
- **WHEN** a runtime opens the journal with another key ID
- **THEN** startup fails closed without dispatching or deleting pending events

### Requirement: Effectful pre-dispatch audit and journal commit atomically
Before an effectful adapter writes its first request byte, the core SHALL atomically commit a redacted encrypted pre-dispatch event and `DISPATCHING` attempt row, then issue a single-use permit. If encryption, capacity, disk, lock, or commit fails, the core SHALL issue no permit. Read-only dispatch SHALL use documented best-effort audit behavior with a local health signal on failure.

#### Scenario: Disk fills during pre-dispatch audit
- **GIVEN** an authorized effectful tool
- **WHEN** the audit and dispatch transaction fails because storage is full
- **THEN** neither event nor dispatch row commits, no permit exists, and the target invocation count is zero

#### Scenario: Spool cap is reached
- **GIVEN** the encrypted spool is at its configured byte cap
- **WHEN** an effectful tool requests a new dispatch permit
- **THEN** the call fails before dispatch and the target invocation count is zero

#### Scenario: Successful effectful dispatch
- **GIVEN** an authorized effectful call with available spool capacity
- **WHEN** the adapter receives a permit
- **THEN** its pre-dispatch event and `DISPATCHING` attempt are durable in the same transaction

### Requirement: Post-dispatch delivery does not alter certainty
The runtime SHALL send redacted events through a trusted host drain/ack API with at-least-once semantics and stable event IDs. A sink failure or post-dispatch spool write failure SHALL raise local audit health and SHALL NOT change a `SUCCEEDED`, `FAILED_REPORTED`, or unknown execution outcome. Acknowledgment SHALL be tenant-scoped and occur only after successful sink delivery.

#### Scenario: Sink fails after confirmed success
- **GIVEN** a tool has definitively succeeded
- **WHEN** the host audit sink is unavailable
- **THEN** the tool result remains `SUCCEEDED`, audit health reports failure, and the pending event can be drained later if stored

#### Scenario: Sink fails after ambiguous effect
- **GIVEN** an effectful tool has an unknown outcome
- **WHEN** audit delivery fails
- **THEN** the result remains `UNKNOWN_AFTER_DISPATCH` with `unknown=true` and the unresolved-action guard remains active

#### Scenario: Ack is retried after restart
- **GIVEN** a delivered event was not acknowledged before process death
- **WHEN** the host drains after restart with the same key ID
- **THEN** it receives the same stable event ID and can deduplicate before acknowledging
