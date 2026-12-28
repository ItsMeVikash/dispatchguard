## ADDED Requirements

### Requirement: MCP attempts extend the durable dispatch boundary
Every MCP tool-call attempt SHALL have a distinct journal attempt identity under its invocation and a single-use core permit. The encrypted pre-dispatch audit event and `DISPATCHING` attempt SHALL commit atomically before that attempt's first request byte. A failed transaction SHALL issue no permit. On restart, each unfinished attempt SHALL recover to `UNKNOWN_AFTER_DISPATCH`; recovery SHALL NOT automatically replay it.

#### Scenario: Second attempt needs a new permit
- **GIVEN** one MCP attempt consumed its permit and Rust authorizes a retry
- **WHEN** the adapter prepares the second attempt
- **THEN** a new audit/dispatch transaction and single-use permit precede its first byte

#### Scenario: Audit and journal commit fails
- **GIVEN** an authorized effectful MCP call
- **WHEN** SQLite refuses the combined audit and dispatch transaction
- **THEN** the adapter sends zero tool-call bytes and no permit is issued

#### Scenario: Crash leaves a pending attempt
- **GIVEN** an effectful MCP attempt remained in `DISPATCHING`
- **WHEN** the process restarts
- **THEN** it becomes unknown, the same tenant/tool/scope is guarded, and no automatic retry runs

### Requirement: Existing approval and authorization boundaries apply to MCP
The core SHALL recheck trusted policy, approval token, admission lease, unresolved-action guard, and current drift pin immediately before each MCP attempt. An approval token SHALL remain single-use and bound to the same principal, agent, tenant, arguments, three hashes, policy version, and nonce. No adapter SHALL dispatch or finalize without its matching permit.

#### Scenario: Approval token is replayed
- **GIVEN** a token already used by one invocation
- **WHEN** an MCP call presents it again
- **THEN** the core denies dispatch and the MCP target invocation count is zero

#### Scenario: Approval bindings change
- **GIVEN** an approval token for one principal, tenant, and argument hash
- **WHEN** a different principal, tenant, or argument set tries to resume
- **THEN** the core denies dispatch and the MCP target invocation count is zero

#### Scenario: Approval expires
- **GIVEN** an expired bound approval
- **WHEN** the host resumes the MCP invocation
- **THEN** the result is `APPROVAL_EXPIRED` and the MCP target invocation count is zero

#### Scenario: Permit is absent or consumed
- **GIVEN** an adapter with no active matching permit
- **WHEN** it attempts tool dispatch or finalization
- **THEN** the core refuses it and the target invocation count is zero
