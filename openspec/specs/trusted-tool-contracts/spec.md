# trusted-tool-contracts

## Purpose

Define trusted contract registration, safe defaults, and the callable registration boundary.

## Requirements

### Requirement: Trusted explicit contracts are registered atomically

The Rust core SHALL register a developer-owned ToolContract with stable, nonempty `id`, `name`, `source_type`, `source_id`, `contract_version`, and `owner`, and a present strict-JSON `input_schema`. It SHALL accept Draft 2020-12 boolean or object schema roots, an optional output schema, and optional description, title, annotations, structural extensions, metadata, limits, scope identifier, idempotency, and retry policy. It SHALL strictly parse every JSON-bearing field and reject malformed or duplicate-key JSON and unsafe numeric values before registry insertion. It SHALL validate input and optional output schema documents against Draft 2020-12, treating absent `$schema` as that draft and rejecting explicit other dialects. The v1 self-contained safety profile SHALL allow local `$ref`/`$defs` but SHALL reject external network or file references, unknown schema keywords, and regex patterns requiring backtracking. The core SHALL compile and retain the input validator, compute the three contract hashes, keep the trusted principal allowlist separate from contract data, and reject duplicate tool IDs even when their version changes. Registration SHALL be atomic: no target or contract is retained after any validation failure. Trusted registration SHALL optionally attach a Python policy callback with a stable nonempty policy version and per-tool, tenant-scoped approver rules; allowlist-only registrations SHALL retain a built-in version. Policy and approver configuration SHALL remain separate from the three contract-hash field sets.

#### Scenario: Complete callable contract is registered
- **WHEN** a trusted host registers a valid `PYTHON_CALLABLE` contract and a nonempty principal allowlist
- **THEN** registration returns three immutable fingerprints and the tool is available to authorized calls

#### Scenario: Required identity is missing
- **WHEN** a host registers a contract with an empty owner or source ID
- **THEN** registration returns a typed redacted error, no contract is inserted, and the target invocation count is zero

#### Scenario: Duplicate tool ID
- **WHEN** a host registers a second contract under an existing tool ID with a different contract version
- **THEN** registration returns a duplicate-ID error, the first registration remains authoritative, and the target invocation count is zero

#### Scenario: Invalid schema JSON
- **WHEN** a contract schema contains a duplicate nested key, non-finite number, or integer outside the IEEE-754 safe range
- **THEN** registration rejects the contract before dispatch and the target invocation count is zero

#### Scenario: MCP contract through callable registration
- **WHEN** a host attempts to register `source_type=MCP` with the current Python callable target path
- **THEN** registration rejects the mismatch and the target invocation count is zero

#### Scenario: Invalid Draft 2020-12 schema
- **WHEN** an input or output schema contains a malformed standard keyword value such as `"type": "not-a-type"`
- **THEN** registration returns a typed redacted error, no contract is inserted, and the target invocation count is zero

#### Scenario: Unsupported dialect
- **WHEN** a schema declares an older or unknown `$schema` dialect
- **THEN** registration rejects the contract before target retention

#### Scenario: Self-contained reference
- **WHEN** a valid schema refers to its own `$defs` using a local `$ref`
- **THEN** registration succeeds and the referenced rule is enforced at invocation

#### Scenario: External reference
- **WHEN** a schema refers to a network URL or file path outside the registered document
- **THEN** registration rejects it without fetching that resource or retaining the target

#### Scenario: Unknown keyword or backtracking pattern
- **WHEN** a schema contains a misspelled keyword or a `pattern` requiring backtracking
- **THEN** registration rejects the contract with a redacted error and the target invocation count is zero

#### Scenario: Callback registration requires a version
- **WHEN** a host registers a custom policy callback without a stable nonempty policy version
- **THEN** registration fails before retaining the target and no target invocation occurs

#### Scenario: Existing allowlist-only registration remains valid
- **WHEN** a host registers a valid callable contract with an allowlist and no policy callback
- **THEN** registration succeeds with the built-in policy version and its existing allowlist behavior

#### Scenario: Approver rules do not alter contract hashes
- **WHEN** trusted approver rules or the policy callback configuration change while contract fields remain identical
- **THEN** the three contract-hash values remain identical and any pending approval is governed by its separately bound policy version

### Requirement: Trusted safety fields retain conservative defaults

Omitted `effect` and `failure_semantics` SHALL normalize to `UNKNOWN`; `UNKNOWN` effect SHALL be treated as effectful in retry and guard decisions. MCP annotations, descriptions, metadata, arguments, and model output SHALL NOT set or override these trusted fields. Idempotency SHALL be typed as mode `NONE`, `HEADER(name)`, `META(key)`, or `ARGUMENT(param)`, plus guarantee `NONE` or `PROVIDER_ENFORCED(window)`. A provider-enforced guarantee SHALL require a delivery mode and positive window. Retry policy SHALL contain explicit permissions for proven pre-dispatch retry, atomic reported-failure retry, and read-only unknown retry, all false by default; registration SHALL store these declarations without changing existing runtime retry decisions.

#### Scenario: Unclassified tool has an ambiguous outcome
- **WHEN** a registered tool omitted effect and failure semantics and its callable may have acted without a definitive result
- **THEN** its outcome remains `UNKNOWN_AFTER_DISPATCH` with the unknown flag, retry is denied, and a matching unresolved action blocks replay

#### Scenario: Untrusted annotation claims read-only
- **WHEN** annotations contain a read-only hint but trusted effect is omitted
- **THEN** the registered effect remains `UNKNOWN`, and an ambiguous call is guarded as effectful

#### Scenario: Invalid provider guarantee
- **WHEN** a host declares `PROVIDER_ENFORCED` without a delivery mode or with a zero window
- **THEN** registration fails before dispatch and the target invocation count is zero

#### Scenario: Retry declaration does not grant execution permission
- **WHEN** a contract declares a retry permission but an effectful call has an unknown outcome under the current runtime rules
- **THEN** the existing `DENY_RETRY` decision and unresolved-action block remain in force

#### Scenario: Reported failure may have caused an effect
- **WHEN** an effectful registered tool reports failure with trusted `failure_semantics=UNKNOWN`
- **THEN** the state is `FAILED_REPORTED`, retry is denied, and an unresolved action blocks the same tenant, tool, and scope until authorized resolution

### Requirement: Scope callbacks and registration boundary remain trusted

The Python `Runtime.register` API SHALL accept a frozen `ToolContract`, target callable, trusted principal allowlist, and optional trusted scope callback as separate inputs, and SHALL return Rust-computed immutable `ContractHashes`. A custom callback SHALL require a stable developer-assigned `scope_key_fn_identifier`. Without a custom callback, the default scope SHALL use trusted `principal_id` to cover the whole tool per tenant and principal. Python and PyO3 SHALL NOT reimplement contract hashing or registry policy. The Python target SHALL be retained only after successful core registration.

#### Scenario: Custom scope identifier is missing
- **WHEN** a host registers a custom scope callback without its stable identifier
- **THEN** registration is rejected and the target invocation count is zero

#### Scenario: Default scope separates principals
- **WHEN** principal Alice has an unresolved action for a tool using default scope and principal Bob invokes the same tool in the same tenant
- **THEN** Alice's block does not block Bob, subject to Bob's own policy

#### Scenario: Default scope blocks reworded replay
- **WHEN** a principal repeats an ambiguous effectful call to the same tool with reworded arguments under default scope
- **THEN** the unresolved-action guard denies the repeat and the target invocation count is zero until authorized resolution

#### Scenario: Default scope separates tenants
- **WHEN** tenant A has an unresolved action under default scope and the same principal calls the same tool in tenant B
- **THEN** tenant A's block does not block tenant B, subject to tenant B's own policy

#### Scenario: Registration fails before Python target retention
- **WHEN** the Rust core rejects a contract passed through PyO3
- **THEN** Python retains no callable registration and the target invocation count is zero

### Requirement: Existing dispatch safeguards remain effective after contract registration

Contract registration SHALL NOT bypass the core's immediate deny-by-default authorization, durable `DISPATCHING` write, single-use `DispatchPermit`, unresolved-action guard, or outcome-certainty rules. Registration errors and pre-dispatch panics SHALL fail closed with typed redacted Python errors. A panic after `DISPATCHING` SHALL preserve an explicit unknown effectful outcome. Native hashing SHALL release the GIL; disk-touching invocation operations SHALL stay off the asyncio event loop.

#### Scenario: Policy denies registered tool
- **WHEN** a principal outside a registered tool's trusted allowlist attempts a call
- **THEN** dispatch is denied immediately before dispatch and the target invocation count is zero

#### Scenario: Journal cannot record dispatching
- **WHEN** the journal is locked or full before an effectful registered tool can be dispatched
- **THEN** no permit is issued, the call fails closed, and the target invocation count is zero

#### Scenario: Dispatch follows the durable record
- **WHEN** an authorized effectful registered tool is invoked
- **THEN** its `DISPATCHING` record was durably committed before the target's first action

#### Scenario: Adapter has no valid permit
- **WHEN** a callable adapter attempts to dispatch or finalize without an invocation-bound, single-use permit
- **THEN** the core refuses it and the target invocation count is zero

#### Scenario: Target result is lost after dispatch
- **WHEN** an effectful target may have acted after `DISPATCHING` was committed and its result is lost
- **THEN** the outcome is `UNKNOWN_AFTER_DISPATCH` with its unknown flag, retry is denied, and a matching unresolved action is recorded

#### Scenario: Panic before dispatch
- **WHEN** registration or hashing panics before `DISPATCHING`
- **THEN** PyO3 returns a typed contained-panic error, the host survives, and the target invocation count is zero

#### Scenario: Panic after dispatch
- **WHEN** a panic occurs after `DISPATCHING` for an effectful registered tool
- **THEN** the host survives and reports `UNKNOWN_AFTER_DISPATCH` with its unknown flag and no unsafe replay

#### Scenario: Rejected contract contains a canary secret
- **WHEN** a contract contains a canary secret in metadata, schema, or invalid input
- **THEN** the secret appears in no error, log, audit event, or journal record and the target invocation count is zero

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
