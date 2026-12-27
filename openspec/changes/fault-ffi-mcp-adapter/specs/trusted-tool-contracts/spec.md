## ADDED Requirements

### Requirement: MCP discovery yields a trusted target-bound contract
The runtime SHALL derive MCP ToolContract IDs from immutable trusted server ID plus discovered tool name, with `source_type=MCP`. It SHALL include a stable trusted server-target identifier and declared local policy fields in the local hash while keeping endpoint credentials out of model-visible fields. It SHALL validate the discovered schemas, reject malformed or colliding definitions, and treat server effect annotations only as untrusted hints. Structural extensions SHALL explicitly include security-relevant routing-header declarations after trusted allowlist validation.

#### Scenario: Trusted target changes
- **GIVEN** an MCP tool whose server-target identifier is pinned
- **WHEN** the host changes the trusted target identifier
- **THEN** the local contract hash changes and the update is audited as a developer-owned version change

#### Scenario: Server advertises read-only
- **GIVEN** an unclassified discovered tool with a read-only annotation
- **WHEN** the runtime registers it without host effect classification
- **THEN** its effect remains `UNKNOWN` and every effectful guard and audit rule applies

#### Scenario: Two names collide after ID construction
- **GIVEN** a registered tool ID
- **WHEN** discovery would create the same ID from another definition
- **THEN** registration fails and the newly discovered tool invocation count is zero

#### Scenario: MCP-specific schema extension is vetted
- **GIVEN** a discovered schema with `x-mcp-header` at a statically reachable primitive property
- **WHEN** its path and header exactly match the trusted allowlist
- **THEN** the MCP schema profile accepts that keyword and hashes it as a structural extension

#### Scenario: Unknown schema keyword remains rejected
- **GIVEN** a callable or MCP schema with an unsupported keyword
- **WHEN** the host attempts registration
- **THEN** registration fails and the target invocation count is zero

### Requirement: MCP hashes remain deterministic and tenant-pinned
The existing RFC 8785 three-hash algorithm SHALL remain byte-identical across key order, supported platforms, and the Python reference vectors. The adapter SHALL not silently change a pinned hash because the server reorders equivalent JSON fields. Tenant-scoped pins SHALL not expose or modify another tenant's contract.

#### Scenario: Server reorders schema object keys
- **GIVEN** two equivalent MCP definitions differing only in JSON object-key order
- **WHEN** Rust and the Python reference compute all three hashes
- **THEN** each corresponding hash is byte-identical and no drift review is required

#### Scenario: Another tenant has a different pin
- **GIVEN** tenant A and tenant B use the same server/tool name
- **WHEN** tenant A reviews a changed definition
- **THEN** tenant B's pin is unchanged and tenant B's calls remain subject to its own drift policy
