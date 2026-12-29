# Pydantic Ai Tool Execution

## Purpose

Specify the guarded Pydantic AI tool boundary, certainty mapping, approval and cancellation handling, and replay safety.

## Requirements

### Requirement: A guarded Pydantic agent routes executable tools through DispatchGuard

A guarded Pydantic AI agent SHALL expose only an explicit allowlist of already registered DispatchGuard tool IDs as executable tools. Its adapter-owned toolset SHALL send every parsed executable call to `Runtime.invoke` with a trusted host-supplied `HostContext`; it SHALL NOT invoke a callable or MCP target directly, mint a permit, or retry a Runtime result. Guarded setup SHALL reject direct function tools, executable third-party toolsets, and executable output or capability paths that could bypass DispatchGuard. Framework parsing failures before the toolset SHALL invoke no target.

#### Scenario: Authorized callable passes the guarded boundary
- **WHEN** a guarded agent calls a registered callable with valid arguments and trusted identity
- **THEN** DispatchGuard authorizes, journals `DISPATCHING`, and issues a single-use permit before one target invocation

#### Scenario: Reviewed MCP tool passes the guarded boundary
- **WHEN** a guarded agent calls an allowlisted, reviewed MCP tool
- **THEN** the official-SDK adapter sends its first tool-call byte only after DispatchGuard's durable permit

#### Scenario: A direct executable tool is added beside the guarded toolset
- **WHEN** a host configures a direct function tool or another executable toolset on the guarded agent
- **THEN** guarded setup rejects the agent before model tool execution and the unguarded target invocation count is zero

#### Scenario: Model tries to supply another identity
- **WHEN** tool arguments or Pydantic metadata name another principal, agent, or tenant
- **THEN** DispatchGuard uses the trusted host context and the spoofed identity grants no authority

#### Scenario: Trusted identity is missing
- **WHEN** the host context callback cannot supply a valid identity
- **THEN** the call fails closed before dispatch and the target invocation count is zero

#### Scenario: Framework rejects malformed tool JSON
- **WHEN** Pydantic rejects a model tool call before the guarded toolset receives parsed arguments
- **THEN** no target is invoked and the framework pre-call limit is observable to the host

### Requirement: Framework results preserve DispatchGuard certainty and replay decisions

The adapter SHALL map core result metadata without deriving retry or effect semantics in Python. `UNKNOWN_AFTER_DISPATCH` and `CANCELLED_AFTER_DISPATCH` SHALL remain neutral structured results with `unknown=true`, `do_not_retry` as computed by the core, and fixed model-safe escalation text; they SHALL NOT become Pydantic `ToolFailed` or `ModelRetry`. An effectful `FAILED_REPORTED` with `effect_uncertain=true` SHALL preserve that state and uncertainty in a neutral result. Only `FAILED_REPORTED` with core-classified `effect_uncertain=false` MAY use redacted `ToolFailed`. MCP `isError` SHALL remain `FAILED_REPORTED` and SHALL never alone prove no effect. The unresolved-action guard, not model obedience, SHALL block a new ambiguous effectful call until authenticated `resolve()`.

#### Scenario: Response is lost after dispatch
- **WHEN** an effectful guarded tool may have acted and its response is lost
- **THEN** the model result says `UNKNOWN_AFTER_DISPATCH`, `unknown=true`, and `do_not_retry=true` without a failed outcome

#### Scenario: Model rewords an ambiguous action
- **WHEN** a model makes a new call with reworded arguments for the same tenant, tool, and scope after an ambiguous effectful result
- **THEN** DispatchGuard returns `DENIED` with `UNRESOLVED_PRIOR_ACTION` and the target invocation count for the new call is zero

#### Scenario: A restarted agent repeats an ambiguous action
- **WHEN** a guarded agent restarts after an effectful call was left in `DISPATCHING` and calls the same tenant, tool, and scope
- **THEN** recovery reports the earlier call unknown, the new call is guard-blocked, and its target invocation count is zero

#### Scenario: Unknown effect class is effectful
- **WHEN** a guarded tool with effect class `UNKNOWN` ends with an uncertain outcome
- **THEN** its new same-tenant, same-tool, same-scope invocation is denied before target execution until resolution

#### Scenario: MCP reports isError with uncertain effect
- **WHEN** a guarded MCP target returns `isError=true` under unknown failure semantics
- **THEN** the model result preserves `FAILED_REPORTED` and `effect_uncertain=true`, and a new matching invocation reaches no target

#### Scenario: Reported failure has no core-classified effect uncertainty
- **WHEN** a guarded call returns `FAILED_REPORTED` with `effect_uncertain=false`
- **THEN** a redacted `ToolFailed` can reach the model without changing DispatchGuard's `FAILED_REPORTED` state

#### Scenario: Success output is withheld
- **WHEN** a guarded target succeeds but its output exceeds the configured model-output limit
- **THEN** the model receives a redacted withheld-output result and the DispatchGuard outcome remains `SUCCEEDED`

#### Scenario: A separate tenant calls the same tool
- **WHEN** tenant A has an unresolved action and tenant B calls the same tool and scope with its own trusted context
- **THEN** tenant A's record does not block tenant B, subject to tenant B's policy

#### Scenario: Authenticated resolution clears the block
- **WHEN** an authenticated host actor resolves an unresolved record and the guarded agent later calls the matching scope
- **THEN** the old record no longer blocks the new invocation, which still undergoes current policy and permit checks

### Requirement: Approval and cancellation retain host and core authority

The adapter SHALL use Pydantic deferral for `AWAITING_APPROVAL` while the trusted host retains the original arguments, invocation ID, context, and authenticated approver. Only `Runtime.issue_approval` and `Runtime.resume` SHALL authorize dispatch. A Pydantic approval flag, deferred answer, `answered_by`, changed arguments, or model text SHALL NOT authorize it. Guarded tools SHALL use Runtime deadlines without a Pydantic per-tool timeout that emits retry feedback. Agent-run cancellation SHALL be returned to the host without treating a possible remote effect as rolled back.

#### Scenario: Policy requires approval
- **WHEN** a guarded invocation returns `AWAITING_APPROVAL`
- **THEN** the Pydantic run defers, no permit exists, and the target invocation count is zero

#### Scenario: A trusted approver resumes the original call
- **WHEN** the host authenticates an allowed approver and resumes with the original arguments and trusted context
- **THEN** DispatchGuard checks the bound token and current policy, commits `DISPATCHING`, and only then invokes the target

#### Scenario: Client claims an approval without a DispatchGuard token
- **WHEN** a client supplies Pydantic approval data without a valid DispatchGuard resume
- **THEN** the target invocation count is zero

#### Scenario: Approval binding changes
- **WHEN** a pending invocation is resumed with changed arguments, principal, agent, tenant, or contract hashes
- **THEN** DispatchGuard denies dispatch and the target invocation count is zero

#### Scenario: Approval token expires or is replayed
- **WHEN** the host resumes with an expired or already consumed approval token
- **THEN** DispatchGuard refuses dispatch and the target invocation count is zero

#### Scenario: Approval wait survives a framework run but not Runtime restart
- **WHEN** a deferred Pydantic run is resumed after DispatchGuard's in-memory pending approval was lost on restart
- **THEN** the old token cannot dispatch, the target invocation count is zero, and the host must request approval again

#### Scenario: Cancellation before durable dispatch
- **WHEN** a guarded run is cancelled before `DISPATCHING`
- **THEN** the target invocation count is zero and no framework retry is scheduled

#### Scenario: Cancellation after durable dispatch
- **WHEN** a guarded run is cancelled after `DISPATCHING` for an effectful tool
- **THEN** the host observes cancellation while DispatchGuard preserves unknown-effect evidence and blocks a new matching call before target invocation

#### Scenario: Runtime deadline expires after dispatch
- **WHEN** an effectful guarded invocation reaches its Runtime deadline after durable dispatch
- **THEN** uncertainty remains explicit and Pydantic emits no per-tool timeout retry prompt

### Requirement: Framework mapping does not reveal secrets or bypass core failure handling

The adapter SHALL expose only bounded model-safe result content and SHALL NOT include raw arguments, credentials, headers, approval tokens, tenant identifiers, journal IDs, or raw target errors in escalation text, logs, journal rows, or audit events. A typed native error or panic before durable dispatch SHALL fail closed. A panic or failed finalization after dispatch SHALL retain unknown outcome and the effectful guard. A locked, full, or read-only journal SHALL issue no permit for a new effectful call.

#### Scenario: Canary values span inputs and outputs
- **WHEN** arguments, headers, target errors, and outputs contain canary secrets
- **THEN** no canary appears in framework escalation text, audit events, journal rows, logs, or returned errors

#### Scenario: Journal refuses the dispatch commit
- **WHEN** a locked, full, or read-only journal refuses `DISPATCHING` for an effectful guarded call
- **THEN** no permit is issued and the target invocation count is zero

#### Scenario: Native panic before dispatch
- **WHEN** an injected native panic occurs before a guarded call's durable `DISPATCHING`
- **THEN** a typed redacted error reaches the host and the target invocation count is zero

#### Scenario: Native panic after dispatch
- **WHEN** an injected native panic occurs after `DISPATCHING` for an effectful guarded call
- **THEN** the outcome remains unknown and a new matching invocation is guard-blocked before target execution

#### Scenario: A permit is missing or reused
- **WHEN** an adapter tries to invoke or finalize a guarded target without a fresh matching permit
- **THEN** the core refuses it and no additional target invocation occurs

#### Scenario: Admission is overloaded
- **WHEN** bounded preflight or admission is overloaded before dispatch
- **THEN** the call returns a redacted pre-dispatch result and the target invocation count is zero
