# Mcp Tool Execution

## Purpose

Specify trusted official-SDK MCP discovery and permit-gated tool execution with conservative transport evidence.

## Requirements

### Requirement: Trusted MCP server registration and discovery
The runtime SHALL accept MCP servers only from trusted host configuration with immutable server ID, tenant scope, allowlisted HTTPS endpoint, explicit proxy and fallback policy, bounded credential provider, and exact argument-header allowlist. It SHALL use the official MCP Python SDK v2 to discover tool definitions and SHALL register stable `<server-id>/<tool-name>` ToolContracts with effect `UNKNOWN` until the host classifies them. It SHALL reject collisions, disallowed endpoints, redirects, implicit proxy overrides, and unallowlisted `x-mcp-header` declarations. Loopback HTTP SHALL be test-only.

#### Scenario: Trusted server discovers a tool
- **GIVEN** a host-approved HTTPS server and tenant
- **WHEN** the official SDK discovers tool `search`
- **THEN** the registry has a tenant-scoped `<server-id>/search` contract with `UNKNOWN` effect and a trusted target-bound local hash

#### Scenario: Model attempts to redirect the tool
- **GIVEN** a registered MCP tool
- **WHEN** model arguments contain another URL, credential, tenant, or server ID
- **THEN** the configured endpoint and trusted identity remain authoritative and the unauthorized endpoint receives zero requests

#### Scenario: Discovered header declaration is not trusted
- **GIVEN** a server definition contains an `x-mcp-header` path not in its trusted allowlist
- **WHEN** the runtime discovers or refreshes that definition
- **THEN** registration or refresh fails closed and the tool invocation count is zero

### Requirement: Negotiated protocol and bounded credentials
The adapter SHALL negotiate the 2026-07-28 stateless HTTP path through the official SDK and SHALL allow legacy fallback only according to trusted policy, with ALLOW plus redacted warning as the default and DENY available for strict profiles. It SHALL record the negotiated protocol version in audit events, advertise no elicitation or sampling capability, and SHALL run credential providers in bounded off-loop workers within the call deadline. It SHALL keep credentials out of contracts, arguments, journal, audit, errors, and logs.

#### Scenario: Legacy fallback is allowed
- **GIVEN** a trusted server that supports only legacy Streamable HTTP and fallback ALLOW
- **WHEN** the adapter negotiates the connection
- **THEN** the tool can be called through the legacy SDK path and its audit event identifies the negotiated version

#### Scenario: Strict profile rejects legacy
- **GIVEN** a trusted server with fallback DENY
- **WHEN** modern discovery indicates a legacy-only server
- **THEN** no tool-call request is sent and the target invocation count is zero

#### Scenario: Credential provider stalls
- **GIVEN** a credential provider that exceeds its bounded deadline
- **WHEN** a tool call needs credentials
- **THEN** the call ends before dispatch with a redacted result and the target invocation count is zero

### Requirement: Every MCP tool call is permit-gated and evidence-classified
The adapter SHALL send no `tools/call` request byte until the core has rechecked policy, guard, drift, admission, and approval, durably committed the pre-dispatch audit event and `DISPATCHING`, and issued a single-use permit for that attempt. The core SHALL classify typed observed transport evidence according to the adapter evidence table. Unproven pre-dispatch status SHALL be unknown after possible write. MCP `isError` SHALL be `FAILED_REPORTED`, never definite no-effect.

#### Scenario: Authorized call reaches server
- **GIVEN** a valid tool call with trusted authorization and no drift block
- **WHEN** the adapter sends the first tool-call byte
- **THEN** the matching attempt has a durable `DISPATCHING` record and pre-dispatch audit event and a consumed permit

#### Scenario: Policy or guard blocks at final check
- **GIVEN** preflight allowed a call but final policy denies or an unresolved action now blocks it
- **WHEN** the adapter requests a dispatch permit
- **THEN** it receives no permit and the MCP tool invocation count is zero

#### Scenario: Transport drops after request write
- **GIVEN** an effectful tool call whose request may have reached the server
- **WHEN** the connection resets before a complete result
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with `unknown=true` and the guard blocks a new invocation

#### Scenario: Tool reports an error
- **GIVEN** a complete MCP tool result with `isError=true`
- **WHEN** the adapter reports that result
- **THEN** the state is `FAILED_REPORTED` and is never classified as proven no-effect

#### Scenario: Unexpected input is required
- **GIVEN** the runtime advertised no elicitation or sampling capability
- **WHEN** a tool still returns an input-required result
- **THEN** the result is `FAILED_REPORTED` with `UNSUPPORTED_INPUT_REQUEST` and no continuation request is sent

### Requirement: MCP output remains bounded and untrusted
The adapter SHALL enforce a finite wire-response byte cap while receiving HTTP content and a separate finite model-output JSON byte cap. It SHALL withhold oversized content without truncating it into a model-visible result. A fully received confirmed result over the model-output cap SHALL remain `SUCCEEDED` with `output_withheld=true`; a stream stopped at the wire cap before a definitive result or otherwise cut SHALL remain unknown with output withheld. It SHALL preserve valid structured content and tool errors only within both caps.

#### Scenario: Complete response exceeds the model cap
- **GIVEN** a completed MCP tool response within the wire cap but larger than the model-output cap
- **WHEN** the adapter finalizes the call
- **THEN** the result remains `SUCCEEDED` with output withheld and no truncated content exposed

#### Scenario: Wire cap stops an incomplete response
- **GIVEN** an MCP stream that exceeds the wire-response cap before a definitive result
- **WHEN** the adapter stops reading
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with output withheld and `unknown=true`

#### Scenario: Stream is cut before completion
- **GIVEN** a tool response stream that stops before a definitive result
- **WHEN** the adapter finalizes the call
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with output withheld and `unknown=true`
