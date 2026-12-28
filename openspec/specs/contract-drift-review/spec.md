# Contract Drift Review

## Purpose

Specify durable tenant/tool contract pins, drift decisions, and authenticated exact review.

## Requirements

### Requirement: Three independent durable contract pins
The runtime SHALL durably pin the observed structural, semantic, and local contract hashes by tenant and stable tool ID. It SHALL compare a discovered or refreshed definition with the exact pin and SHALL default structural drift to REJECT, semantic drift to REQUIRE_REVIEW, and local changes to an audited developer-owned version update. Semantic ACCEPT_WITH_AUDIT SHALL be available only for READ_ONLY tools or an explicit development profile.

#### Scenario: Server changes its input schema
- **GIVEN** a pinned production MCP tool
- **WHEN** its refreshed structural hash differs
- **THEN** dispatch is rejected and the MCP tool invocation count is zero

#### Scenario: Server changes description
- **GIVEN** a pinned production MCP tool
- **WHEN** only its semantic hash differs
- **THEN** the call requires trusted review and the MCP tool invocation count is zero

#### Scenario: Unclassified tool requests relaxed semantic policy
- **GIVEN** a tool whose effect remains `UNKNOWN`
- **WHEN** configuration requests semantic ACCEPT_WITH_AUDIT outside a development profile
- **THEN** the runtime rejects that configuration and performs zero target calls

### Requirement: Trusted exact review is atomic and tenant-isolated
`Runtime.diff` SHALL expose a redacted structured comparison of observed and pinned hash categories. `Runtime.review` SHALL require a host-authenticated reviewer on the tenant/tool allowlist and SHALL compare-and-swap the exact observed three-hash tuple, recording its audit event in the same transaction. A stale review SHALL fail; model arguments and server annotations SHALL grant no review authority.

#### Scenario: Authenticated reviewer pins observed change
- **GIVEN** a current observed hash tuple and an authorized reviewer for the tenant/tool
- **WHEN** the reviewer approves that exact tuple
- **THEN** the durable pin and review audit event commit together and a subsequent exact-match call can proceed

#### Scenario: Definition changes after diff
- **GIVEN** a reviewer saw one observed tuple
- **WHEN** the server presents a newer tuple before review commits
- **THEN** the stale review fails and no call under the newer tuple is dispatched

#### Scenario: Reviewer crosses tenant boundary
- **GIVEN** a reviewer authorized only for tenant A
- **WHEN** that reviewer attempts to pin tenant B's tool
- **THEN** tenant B's pin is unchanged and its target invocation count is zero

### Requirement: Drift checks respect cache freshness and final authorization
The adapter SHALL compare definitions at registration, after negotiated cache expiry, and before DESTRUCTIVE calls when configured. The core SHALL perform a final drift decision before each dispatch. A process restart SHALL preserve pins and review history. Documentation SHALL state that a server may swap a definition between the final check and `tools/call`.

#### Scenario: Restart retains review boundary
- **GIVEN** a tenant/tool pin and an unreviewed semantic change
- **WHEN** the runtime restarts and the call is retried
- **THEN** the changed tool remains blocked with zero target calls

#### Scenario: Destructive tool changes before call
- **GIVEN** per-call checking is enabled for a DESTRUCTIVE tool
- **WHEN** the refreshed definition differs just before dispatch
- **THEN** the core withholds a permit and the target invocation count is zero
