## ADDED Requirements

### Requirement: Registered definitions can be read for guarded framework exposure

The Runtime SHALL provide a read-only projection of each already registered, trusted tool's stable ID, model-facing name, description, and input schema to build an explicit guarded toolset. The projection SHALL not register tools, authorize execution, issue a permit, bypass MCP review, or expose credentials, policy callbacks, approval tokens, raw invocation data, or target results. Invocation SHALL still use the current contract and drift policy.

#### Scenario: Host exposes a registered callable
- **WHEN** the host selects a registered callable ID for the guarded toolset
- **THEN** the model-facing definition comes from the registered contract and the target has not been invoked

#### Scenario: Host selects an unregistered ID
- **WHEN** a host selects a tool ID absent from the Runtime registry
- **THEN** guarded setup rejects it and the target invocation count is zero

#### Scenario: MCP definition changes after exposure
- **WHEN** a reviewed MCP tool's definition changes after the guarded toolset was built
- **THEN** current Runtime drift checks deny unreviewed dispatch and the MCP target invocation count is zero

#### Scenario: Read-only projection contains no authority
- **WHEN** a caller reads a registered tool definition
- **THEN** it receives no credential, policy callback, approval token, permit, or raw invocation value
