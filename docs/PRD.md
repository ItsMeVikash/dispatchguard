 Tool Execution Contract Runtime
 Technical Product Requirements Document (PRD)

 Version                      1.1 (Final) - Rust core

 Date                         17 December 2026

 Status                       Final specification. Scope and design are frozen for implementation. The go/no-go validation gates in
                              Section 19 are the first project phase; they have not yet been run, so no claim here is customer-validated.

 Category                     Embeddable, framework-neutral execution safety layer for AI agent tool calls (Rust core, Python API)

 Implementation               Rust core (state machine, journal, guard, hashing, validation, policy, approval) exposed to Python through
                              PyO3 bindings and maturin wheels. Public API, asyncio integration, and adapters in Python.

 License candidate            Apache-2.0

 Name                         Provisional. Adjacent open-source projects use similar vocabulary (see 1.3); check naming before
                              publishing.



 1. Executive summary
 1.1 Product vision
 A small, embeddable runtime that standardizes how AI applications authorize, execute, track, and recover from tool
 calls. It works alongside existing agent frameworks and tool providers instead of replacing them, and gives MCP tools,
 Python functions, and (P1) fixed HTTP APIs one execution boundary. On every invocation it makes explicit: who is
 calling, which reviewed contract is being called, whether the action is effectful, whether policy and approval were
 satisfied, whether the request may have reached the target, whether the outcome is confirmed or unknown, whether a
 replay is safe (at transport level and at model level), and what is recorded.

 1.2 Positioning
 A framework-neutral execution contract for AI tools. Keep your agent framework, MCP servers, APIs, and Python
 functions. Add one execution boundary for policy, outcome certainty, replay safety, contract integrity, and audit.

 1.3 Landscape and honest differentiation
 Based on package descriptions and articles only (not hands-on testing), the following already exist: idempotency
 guards for agent tool calls (tool-once, latch), an execution-contract and fault-harness library with a durable local
 ledger and an explicit UNKNOWN status (Dataoad), a trace analyzer for duplicate side effects (dupeffect), plus widely
 circulated guidance on idempotency keys and outcome reconciliation. General durable-execution engines (Temporal,
 DBOS, Restate) cover workflow recovery. This project therefore must not claim novelty for ambiguous-outcome
 handling or idempotency keys. Its intended differentiation is the combination of:
  • (a) trusted effect classes, authorization, and approval binding enforced identically across MCP and Python tools;
  • (b) MCP contract-drift detection with split policies and tool-poisoning-aware defaults;
  • (c) replay prevention that holds even when the model re-plans (unresolved-action guard plus a framework
     adapter);
  • (d) a published conformance and fault-injection suite that any adapter must pass.
 If Gate B shows an existing project covers (a)-(d) acceptably, the correct outcome is to contribute upstream rather
 than ship a competing library.

 1.4 Decision: Rust core, and what it does and does not buy
 The core is implemented in Rust and shipped to Python as a native extension. Reasons: (1) memory safety in a
 component that sits on a security boundary and parses untrusted tool metadata and arguments; (2) one authoritative
 implementation of states, canonical hashing, the unresolved-action guard, and approval verification that other
 bindings (Node, Go) and a future standalone service can reuse instead of re-implementing semantics per language;
 (3) deterministic, low-allocation canonicalization, validation, and policy evaluation with headroom at high tool counts;
 (4) journal durability and locking handled without GIL contention.
 It does not make network-bound tool calls faster, and it does not make the semantics correct; correctness is proven
 by the fault suite (Section 15). It adds real costs that this PRD budgets for: platform wheels, an FFI boundary where



Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                    Page 1
 GIL release, cancellation, and panics must be handled, and a two-language contributor barrier. The MCP client
 remains the official Python SDK; a Rust MCP client is not built. The Rust MCP SDK (reported as beta at the
 2026-07-28 release; recheck) is considered only for the P2 standalone service.


 2. Problem statement
 Applications combine payment APIs, MCP servers, Python functions, database tools, internal services, and SaaS
 integrations. Each has different error handling, retries, timeouts, identity propagation, and logging. Five failure classes
 follow.

 Class                        Example                                                 Required runtime behavior

 Ambiguous outcome            Refund processed, response lost, caller times out. A    Distinguish confirmed failure from uncertainty; never
                              replay duplicates the refund.                           silently convert uncertainty to failure.

 Crash window                 Process dies after the request left but before the      Journal intent durably before the first byte is sent;
                              response was recorded. After restart nothing            recover in-flight calls as UNKNOWN.
                              remembers the call.

 Model-level replay           Tool returns a timeout; the framework feeds it to the   Return a non-retryable, structured result and block
                              model; the model calls again, possibly with reworded    same-scope replays until resolved.
                              arguments.

 Inconsistent                 A tool hidden at discovery is still callable through    Authorize immediately before dispatch using trusted
 authorization                another path.                                           context, identically for all adapters.

 Contract drift               A server changes a schema, description, or              Detect, classify (structural vs semantic), apply an
                              annotation after review.                                explicit policy.

 Also in scope: inconsistent failure semantics (timeout, validation failure, transport failure, remote tool error, output
 limit, cancellation must stay distinguishable).


 3. Target users and non-goals
 Primary: Python backend engineers running production agents with several tools; small AI teams integrating multiple
 MCP servers and APIs. Secondary: framework maintainers, platform teams, security reviewers. Initial profile: a
 developer who already has a framework and working tools, will not migrate, and wants consistent execution controls
 without rewriting the agent loop.
 Non-goals. Not an agent framework, LLM router, workflow engine, MCP marketplace, general API gateway,
 replacement for the official MCP SDK (no Rust MCP client in v1), container sandbox, authorization provider, OAuth
 client, distributed transaction manager, tool discovery or search engine, exactly-once guarantee, or defense against
 prompt injection. The host application and downstream services remain responsible for their own authentication,
 authorization, business rules, and data protection.


 4. Goals and priorities
 Priority                Goals

 P0 (v0.1)               Common contract; sync/async Python adapter; one MCP adapter (stateless 2026-07-28 HTTP); authorization
                         and approval before dispatch; explicit outcome certainty; durable write-ahead journal (SQLite default);
                         unresolved-action guard; deadlines and cancellation; bounded concurrency; post-dispatch output limits;
                         three-part fingerprinting with drift policies; structured redacted audit events with delivery semantics; one
                         framework adapter; Rust core crate with PyO3 bindings and tested wheels for every claimed platform;
                         fault-injection and conformance suite.

 P1                      Fixed-endpoint HTTP adapter; MCP multi round-trip support; MCP Tasks-extension reconciliation; second
                         framework adapter; OpenTelemetry spans; published Rust crate API; Node or Go bindings; Rust-native MCP
                         adapter for the standalone service.

 P2                      Shared journal backends (Postgres/Redis) for multi-replica deduplication; process-isolated Python executor;
                         standalone service or virtual MCP endpoint; multi-tenant policy administration; admin UI.



 5. Core domain model
 5.1 ToolContract (trusted, developer-owned)


Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                       Page 2
 Fields: id, name, source_type, source_id, input_schema (JSON Schema 2020-12), output_schema, description, title,
 annotations, effect, failure_semantics, idempotency, retry_policy, scope_key_fn, contract_version,
 server_structural_hash, server_semantic_hash, local_contract_hash, max_execution_time, max_output_bytes,
 owner, metadata.
 Field                        Values and rules

 effect                       READ_ONLY, WRITE, DESTRUCTIVE, UNKNOWN. Default UNKNOWN, which is treated as effectful for
                              every retry and guard decision. MCP annotations (readOnlyHint etc.) are untrusted review hints and never
                              set this field.

 failure_semantics            ATOMIC (a reported failure proves no effect occurred; developer must assert this) or UNKNOWN (default: a
                              reported failure may follow a partial effect). Drives retry safety after FAILED_REPORTED.

 idempotency                  mode NONE (default), HEADER(name), META(key), or ARGUMENT(param); guarantee NONE or
                              PROVIDER_ENFORCED(window). See Section 9.

 scope_key_fn                 Optional function mapping validated arguments to a string (e.g. invoice_id). Defines the blast radius of an
                              unresolved action. Default: constant, i.e. the whole tool per tenant and principal.


 5.2 InvocationContext
 principal_id, agent_id, tenant_id, session_id, correlation_id, deadline, intent_id (optional, host-supplied, e.g. run and
 step), metadata. Identity fields must come from trusted application code, never from model-generated arguments.
 Approval tokens are passed to resume(), not embedded in the context.

 5.3 ExecutionPolicy and approval
 Decisions: ALLOW, DENY, REQUIRE_APPROVAL. Policy receives context, contract, validated arguments, and
 metadata. v0.1 ships the policy interface and a declarative allowlist; no new policy language. Policy evaluation has its
 own timeout; failure or timeout means DENY.
 Approval. REQUIRE_APPROVAL moves the invocation to AWAITING_APPROVAL and returns an approval request
 to the host. The host authenticates the approver and issues a token: HMAC-SHA256 (or asymmetric signature) over
 canonical JSON of {invocation_id, tool_id, principal_id, agent_id, tenant_id, arguments_hash, server_structural_hash,
 server_semantic_hash, local_contract_hash, policy_version, approver_id, issued_at, expires_at, nonce}. The runtime
 recomputes every bound value at resume(), compares in constant time, rejects expired tokens, and records the nonce
 in the journal so a token is single-use. Because the journal stores only hashes, the host re-submits the original
 arguments at resume() and the runtime verifies the hash. Approval wait time is not counted against the execution
 deadline; resume() takes a fresh deadline. Pending approvals do not survive a restart in v0.1 and must be
 re-requested.

 5.4 ExecutionState
 State                                               Terminal    Meaning

 CREATED                                             no          Invocation received; invocation_id assigned.

 REJECTED_INVALID                                    yes         Arguments or contract resolution failed before any policy or dispatch.

 VALIDATED                                           no          Arguments valid against the contract.

 DENIED                                              yes         Policy denied, drift policy rejected, or an unresolved prior action blocks
                                                                 this scope (reason code recorded).

 AWAITING_APPROVAL                                   no          Paused before dispatch pending a bound, single-use approval.

 APPROVAL_EXPIRED                                    yes         No valid token before expiry.

 DISPATCHING                                         no          Journal has durably recorded intent; the adapter may now write. Treated
                                                                 as dispatched for all recovery logic.

 SUCCEEDED                                           yes         Definitive success received (output may still be withheld for size).

 FAILED_PRE_DISPATCH                                 yes         No request left the process (evidence: PROVEN_LOCAL), or the server
                                                                 rejected it at the protocol layer before processing (evidence:
                                                                 SERVER_REJECTED).

 FAILED_REPORTED                                     yes         The remote side reported failure (e.g. MCP isError). Whether an effect
                                                                 occurred depends on failure_semantics.

 UNKNOWN_AFTER_DISPATCH                              no*         The request may have reached the target and the outcome is not known.
                                                                 *Terminal for the call but open until resolved.




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                      Page 3
 State                                               Terminal    Meaning

 CANCELLED_PRE_DISPATCH                              yes         Cancelled before DISPATCHING.

 CANCELLED_AFTER_DISPATCH                            no*         Cancelled locally after DISPATCHING; remote execution may continue.
                                                                 Treated as unknown for effectful tools.

 RESOLVED_APPLIED /                                  yes         An unknown outcome resolved by a host actor or a reconciler (Section
 RESOLVED_NOT_APPLIED /                                          5.5).
 RESOLVED_ABANDONED

 The DISPATCHING state makes the write ordering explicit: it is journaled before the first byte is written. A generic runtime
 cannot know when a remote server starts processing, so the rule is conservative: once DISPATCHING is recorded, absence of
 proof of non-delivery means unknown.

 5.5 RetryDecision and the unresolved-action guard
 RetryDecision values: ALLOW_RETRY, DENY_RETRY, REQUIRES_RECONCILIATION,
 REQUIRES_IDEMPOTENCY. A decision applies to replay of the same logical operation, not to a new, corrected call
 (for example after REJECTED_INVALID). Default for any effectful tool (WRITE, DESTRUCTIVE, UNKNOWN) after
 UNKNOWN_AFTER_DISPATCH, CANCELLED_AFTER_DISPATCH, or FAILED_REPORTED with
 failure_semantics UNKNOWN: DENY_RETRY.
 Unresolved-action guard. Idempotency keys cannot catch a model that re-plans with reworded arguments. When an
 effectful call ends in one of the states above, the runtime writes an UnresolvedAction record keyed by (tenant_id,
 tool_id, scope_key). Until it is resolved, every invocation matching that key is rejected before dispatch with state
 DENIED and reason UNRESOLVED_PRIOR_ACTION. Resolution happens through runtime.resolve(record_id,
 outcome, actor) by an authenticated host actor (APPLIED, NOT_APPLIED, ABANDONED) or by a P1 reconciler. The
 record lives in the journal, so the guard survives restarts. The structured result handed to the framework carries
 do_not_retry=true and a short, model-safe message instructing escalation to a human. The guard, not model
 compliance, is what enforces replay safety.

 5.6 AuditEvent and journal record
 AuditEvent: event_id, invocation_id, tool_id, server_structural_hash, server_semantic_hash, local_contract_hash,
 policy_version, principal_id, agent_id, tenant_id, execution_state, evidence, retry_decision, duration_ms,
 error_category, output_withheld, protocol_version (MCP), arguments_hmac, hmac_key_id, timestamp,
 redaction_profile. arguments_hmac is a keyed HMAC (plain hashes of low-entropy arguments are reversible) usable
 for correlation without logging content. Raw credentials are never recorded; full arguments and results are omitted by
 default.


 6. Functional requirements
 ID                 Requirement                                                                                                Pri

 FR-001             Register tools with stable IDs and explicit contracts.                                                     P0

 FR-002             Execute sync and async Python callables with documented cancellation semantics.                            P0

 FR-003             Integrate with the official MCP Python SDK (v2, stateless Streamable HTTP, 2026-07-28), with               P0
                    documented negotiation of older servers.

 FR-004             Validate arguments against the contract (JSON Schema 2020-12).                                             P0

 FR-005             Evaluate trusted policy and approval binding before dispatch, identically for every adapter.               P0

 FR-006             Represent unknown outcomes explicitly; never convert unknown to failure.                                   P0

 FR-007             Prevent unsafe replay: transport level (retry matrix) and model level (guard plus framework adapter).      P0

 FR-008             Absolute per-invocation deadline and cancellation; approval wait excluded.                                 P0

 FR-009             Global and per-tool concurrency limits with bounded queues and explicit overload errors.                   P0

 FR-010             Enforce max_output_bytes; withhold oversized output without changing a confirmed outcome.                  P0

 FR-011             Emit structured, redacted audit events with defined delivery semantics.                                    P0

 FR-012             Compute server_structural_hash, server_semantic_hash, local_contract_hash deterministically (RFC           P0
                    8785).

 FR-013             Durable write-ahead InvocationJournal interface with SQLite default; crash recovery to                     P0
                    UNKNOWN_AFTER_DISPATCH.



Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                   Page 4
 ID                 Requirement                                                                                                    Pri

 FR-014             Unresolved-action guard and resolve() API.                                                                     P0

 FR-015             One framework adapter that surfaces ambiguous outcomes as non-retryable.                                       P0

 FR-016             Drift detection with per-hash policies (REJECT, REQUIRE_REVIEW, ACCEPT_WITH_AUDIT) and review P0
                    API.

 FR-017             Fixed-endpoint HTTP adapter.                                                                                   P1

 FR-018             MCP multi round-trip requests via resume(); Tasks-extension reconciliation.                                    P1

 FR-019             OpenTelemetry-compatible tracing.                                                                              P1

 FR-020             Second framework adapter.                                                                                      P1

 FR-021             Shared journal backends; process-isolated executor; standalone gateway.                                        P2

 FR-022             Rust core with PyO3 bindings: permit-gated dispatch, GIL released for I/O, typed errors, panic                 P0
                    containment, tested wheels.



 7. Execution lifecycle
  • 1. Receive invocation, assign invocation_id (CREATED). Resolve the registered contract; unknown tool means
      REJECTED_INVALID.
  •   2. Validate arguments (VALIDATED, or REJECTED_INVALID).
  •   3. Check unresolved-action guard for (tenant, tool, scope_key). Blocked means DENIED.
  •   4. Check drift state against the pinned hashes and the configured policy (Section 10).
  •   5. Evaluate policy. DENY goes to DENIED. REQUIRE_APPROVAL without a valid token goes to
      AWAITING_APPROVAL; with a token, verify every binding.
  • 6. Admission: apply concurrency and queue limits within the deadline.
  • 7. Journal write: the Rust core persists DISPATCHING (synchronously and durably for effectful tools) and only
      then issues a single-use DispatchPermit. If the write fails, do not dispatch (fail closed). Emit the pre-dispatch audit
      event.
  • 8. The Python adapter presents the DispatchPermit and dispatches.
  • 9. Normalize response, error, or oversized output; map to a terminal or unknown state using the adapter evidence
      table (Section 8).
  • 10. Journal write: final state, retry decision, UnresolvedAction record if applicable.
  • 11. Emit the final audit event; return ExecutionResult.
 Steps 3-7 execute inside the Rust core. Adapters cannot obtain a DispatchPermit without them, and the core refuses
 to finalize an invocation without its permit (Section 14.5). On startup the runtime scans the journal and converts every
 record left in DISPATCHING into UNKNOWN_AFTER_DISPATCH and creates the corresponding UnresolvedAction
 records. The journal write in step 7 costs a durable commit; the 2 ms latency target (Section 15) applies to the
 read-only path, and effectful-path latency is reported separately.


 8. Retry matrix and adapter evidence
 Situation                                            State                                    Default retry decision

 Invalid arguments / unknown tool                     REJECTED_INVALID                         Not a replay; a corrected call is a new
                                                                                               invocation.

 Policy denial, approval missing, guard block         DENIED / AWAITING_APPROVAL               DENY_RETRY of the same call.

 Failure proven before any byte was written           FAILED_PRE_DISPATCH                      ALLOW_RETRY only if the tool's
                                                      (PROVEN_LOCAL)                           retry_policy allows.

 Server rejected at protocol layer before processing FAILED_PRE_DISPATCH                       Retry only if the cause is transient and
                                                     (SERVER_REJECTED)                         configured.

 Read-only timeout or drop after dispatch             UNKNOWN_AFTER_DISPATCH                   Retry only under explicit policy.

 Effectful timeout or drop after dispatch             UNKNOWN_AFTER_DISPATCH                   DENY_RETRY; create UnresolvedAction.

 Remote reported failure, failure_semantics           FAILED_REPORTED                          ALLOW_RETRY if policy allows.
 ATOMIC




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                       Page 5
 Situation                                                State                                 Default retry decision

 Remote reported failure, failure_semantics               FAILED_REPORTED                       DENY_RETRY; create UnresolvedAction.
 UNKNOWN, effectful

 Provider-enforced idempotency and same key               any unknown state                     ALLOW_RETRY with the same key only.

 Idempotency not available, effectful, unknown            UNKNOWN_AFTER_DISPATCH                REQUIRES_IDEMPOTENCY or
                                                                                                REQUIRES_RECONCILIATION.

 Oversized output, response complete                      SUCCEEDED, output_withheld=true       DENY_RETRY for effectful tools.

 Oversized output, stream cut                             UNKNOWN_AFTER_DISPATCH,               DENY_RETRY for effectful tools.
                                                          output_withheld=true


 8.1 Adapter evidence tables
 Each adapter must publish, and pass conformance tests for, a table mapping observable transport events to states.
 The rule for all adapters: set DISPATCHING before the first write; anything not proven pre-dispatch is unknown. Initial
 tables:

 Adapter / event                                                        Resulting state

 Python: exception raised by callable                                   FAILED_REPORTED (retry by failure_semantics). Callable ran, so
                                                                        never FAILED_PRE_DISPATCH.

 Python: caller timeout, async task cancelled                           UNKNOWN_AFTER_DISPATCH for effectful tools; the callable
                                                                        may swallow cancellation.

 Python: caller timeout, sync callable in worker thread                 UNKNOWN_AFTER_DISPATCH; the worker keeps running and
                                                                        its slot stays counted against concurrency until it returns.

 MCP HTTP: DNS, connect, or TLS failure before any request bytes FAILED_PRE_DISPATCH (PROVEN_LOCAL).
 written

 MCP HTTP: request bytes written, then reset, timeout, or stream        UNKNOWN_AFTER_DISPATCH (effectful) or per read-only policy.
 cut

 MCP HTTP: 401/403, header mismatch (-32020), method not                FAILED_PRE_DISPATCH (SERVER_REJECTED). Each code
 found (-32601) and other protocol errors the spec defines as           must be verified against the spec text before it is added to the
 rejected-before-processing                                             table; unlisted codes are treated as unknown.

 MCP HTTP: 5xx, 502/504 from an intermediary                            UNKNOWN_AFTER_DISPATCH (a proxy may have forwarded the
                                                                        request).

 MCP: result with isError true                                          FAILED_REPORTED. Never FAILED_PRE_DISPATCH; a partial
                                                                        effect is possible.

 MCP: valid result, structured or text content                          SUCCEEDED.



 9. Idempotency specification
  • Who generates the key: the runtime, never the model. key = HMAC(secret, tenant | principal | tool_id | intent_id),
     where intent_id is host-supplied (for example run and step). If absent, it defaults to a hash of (session_id, tool_id,
     canonical arguments), which cannot catch reworded retries; the unresolved-action guard covers that case.
  • How it reaches the tool: declared per contract. HEADER(name) for HTTP-style targets; META(key) for MCP
     servers that document a _meta key; ARGUMENT(param) for tools that take it as a parameter, in which case the
     runtime injects it and the parameter is removed from the model-visible schema. MCP has no standard
     idempotency key; the default is NONE.
  • When a retry is allowed: only with guarantee PROVIDER_ENFORCED, the same key, and inside the
     documented window. Declaring the guarantee is the developer's assertion; the runtime cannot verify it.
  • Conflicts: the same key with different canonical arguments is a local error and is never dispatched.
  • Local deduplication is not downstream idempotency and the documentation must say so. The journal
     prevents this process from replaying; it does not make a non-idempotent provider safe.


 10. Contract integrity
 Three SHA-256 hashes over RFC 8785 (JCS) canonical JSON, each with a domain-separation prefix and algorithm
 version so formats can evolve:



Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                    Page 6
 Hash                             Covers                                                   Why separate

 server_structural_hash           name, input_schema, output_schema,                       Breaking changes. Default policy for a pinned
                                  security-relevant extension keys (for example            production contract: REJECT.
                                  routing-header declarations).

 server_semantic_hash             description, title, annotations.                         Model-visible text and hints. Default:
                                                                                           REQUIRE_REVIEW. ACCEPT_WITH_AUDIT
                                                                                           only for READ_ONLY tools or a development
                                                                                           profile.

 local_contract_hash              effect, failure_semantics, idempotency, retry_policy,    Developer-owned. A local edit is a versioned
                                  limits, scope_key_fn identifier, owner.                  contract update (audited), never reported as
                                                                                           server drift.

  • Why descriptions are not "just noise": descriptions go directly into model context. A silent description change is
     the standard tool-poisoning route, and an annotation flip (e.g. readOnly true to false) is security-relevant. Teams
     that find REQUIRE_REVIEW too noisy may relax it per tool, explicitly.
  • Review API: runtime.diff(tool_id) returns a structured diff; runtime.review(tool_id, reviewer) pins the new hashes.
     The reviewer is authenticated by host code.
  • When the live definition is compared: at registration, when cached list results expire (honor the cache metadata
     in 2026-07-28 list results), on list-change subscription events where available (P1), and per call when the
     contract's effect is DESTRUCTIVE (configurable).
  • Residual race: a tools/call request does not carry a definition hash, so a definition swap between check and call
     cannot be fully prevented. Short cache lifetimes and per-call checks reduce the window; the documentation must
     state the remainder.
  • Limitation: a fingerprint detects definition change. It does not prove the server implementation is trustworthy or
     unchanged.


 11. MCP adapter (2026-07-28)
 Verified from the MCP release announcement, the Tier 1 SDK beta post, and ecosystem write-ups: the 2026-07-28
 revision removes the initialize handshake and Mcp-Session-Id, makes the core request/response and stateless,
 requires Mcp-Method and Mcp-Name headers on Streamable HTTP, carries protocol version and client capabilities in
 per-request _meta, adds a server/discover method, adds cacheable list results, replaces server-initiated sampling and
 elicitation with Multi Round-Trip Requests (MRTR), moves Tasks to an extension, and removes SSE polling and
 resumption. Python v2 of the SDK is part of the Tier 1 set that supports it.

 11.1 Requirements and design consequences
 Spec change                                  Consequence for this runtime

 Stateless core, no session                   No session lifecycle to track on the new path. Connection state reduces to per-request
                                              transport events. Journal and guard hold the only cross-request state.

 Version negotiation and fallback             The SDK client probes server/discover and falls back to initialize for older servers. The
                                              adapter must record the negotiated protocol_version in every audit event, make fallback
                                              configurable (ALLOW with warning by default, DENY for strict profiles), and run the fault
                                              suite on both paths. Legacy sessions add a connection-loss ambiguity source.

 SDK v2 and pre-release history               Depend on the official mcp package with a lower and an upper bound (for example
                                              mcp>=2,<3). Determine the exact minimum version and supported Python versions from the
                                              installed SDK at implementation time; do not hardcode from this document. CI runs against
                                              the minimum and the latest.

 MRTR replaces elicitation and sampling       v0.1 does not advertise elicitation or sampling capabilities in per-request client capabilities.
                                              If a server nevertheless returns an input-required result, map it to FAILED_REPORTED with
                                              error_category UNSUPPORTED_INPUT_REQUEST. P1: surface it as an
                                              INPUT_REQUIRED result and continue via resume(), journaling each round under the same
                                              invocation_id.

 Removal of SSE resumption                    A cut response stream cannot be resumed, so mid-stream cuts are unknown outcomes
                                              more often. Document this and test it.

 Tasks extension                              Gives tools that implement it a status-polling path, which makes
                                              REQUIRES_RECONCILIATION implementable for those tools. P1; contract flag
                                              reconcile=TASKS.

 Cacheable list results                       Drives drift-check timing (Section 10).



Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                      Page 7
 Spec change                                  Consequence for this runtime

 Header-based routing, HeaderMismatch         Header values must never come from model-controlled arguments. Header mismatch errors
 error                                        map to FAILED_PRE_DISPATCH (SERVER_REJECTED) once verified against the spec.

 Authorization hardening (issuer              Out of scope. Auth is delegated to the SDK and host. Tokens never enter the journal, audit
 validation, client ID metadata documents)    events, or errors.

 The adapter supports one tested transport (Streamable HTTP). It must discover definitions, register contracts with
 effect UNKNOWN until classified, preserve MCP tool errors and structured content, enforce the deadline at the
 transport, and treat server annotations as untrusted hints. stdio servers and automatic server installation are excluded
 from v0.1.


 12. Security requirements
 12.1 Authorization
  • Deny by default when policy cannot be evaluated or times out; recheck immediately before dispatch.
  • Bind principal, agent, and tenant to the invocation, the journal, and approvals. Journal keys include tenant_id; no
     cross-tenant reads.
  • Never trust model-provided identity or MCP annotations; keep source-system authorization enabled.

 12.2 Output, secrets, and supply chain
  • Tool output is untrusted data. The runtime enforces size limits and configured redaction; it does not claim to
     remove prompt injection.
  • Output limits for in-process Python callables are post-hoc (memory is already allocated); for HTTP-based adapters
     enforce byte caps while streaming. Oversized output is withheld, not silently truncated and handed to the model,
     and the result says why.
  • Credentials stay out of model-visible schemas, errors, logs, headers stored in metadata, journal rows, and audit
     events.
  • Release hygiene: pinned and reviewed dependencies, SBOM, PyPI trusted publishing, signed tags.

 12.3 HTTP adapter (P1) and local processes
 HTTP: developer-configured destinations only; no model-controlled URLs; restricted redirects; resolved-address
 validation; block loopback, link-local, and private ranges unless explicitly allowed; request and response size limits;
 never forward credentials to an unapproved host. Arbitrary shell execution and stdio server installation are excluded,
 and the library must never claim to sandbox local programs.

 12.4 Native-code security
  • The core crate forbids unsafe code. Any unsafe in the binding crate is isolated, documented, and covered by Miri
     where applicable.
  • HMAC and approval keys live in Rust memory, are zeroized on drop, are compared in constant time, and are
     never returned to Python.
  • Canonicalization and JSON parsing are fuzzed. Cross-language test vectors prove byte-identical hashes.
  • Dependencies are locked and audited (cargo-audit, cargo-deny); wheels are built reproducibly in CI and published
     with trusted publishing.


 13. Reliability requirements
  • Deadlines: one absolute deadline covers guard check, policy, admission, adapter execution, and normalization.
     Approval wait is outside it; resume() takes a new deadline.
  • Cancellation: before DISPATCHING it is CANCELLED_PRE_DISPATCH. After, it is
     CANCELLED_AFTER_DISPATCH and the remote operation may continue; local cancellation is never described
     as rollback.
  • Concurrency: global and per-tool limits, bounded queue, explicit overload error, no unbounded background tasks.
     Timed-out sync callables keep their worker slot counted until they actually return.
  • Threading and event loop: the Rust core is synchronous and runtime-agnostic (no embedded async runtime).
     Deadlines, cancellation, and timers belong to Python asyncio. Any core call that can touch disk runs off the event
     loop and releases the GIL; a test asserts the loop is not stalled.


Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                  Page 8
  • Persistence: SQLite journal (bundled SQLite inside the Rust core) in WAL mode, synchronous commit for
     effectful tools. MemoryJournal is for tests; registering an effectful tool against it logs a warning, or fails in strict
     mode. A single process or single writer is assumed. Multi-replica deduplication requires a shared journal (P2)
     and must not be implied by v0.1 documentation.
  • Recovery: records left in DISPATCHING convert to UNKNOWN_AFTER_DISPATCH at startup. Pending
     approvals are not recovered.
  • Audit delivery: if the pre-dispatch journal or audit event cannot be persisted, effectful tools fail closed (no
     dispatch); read-only tools are best-effort. A post-dispatch audit failure never alters the returned outcome; events
     go to a bounded local spool and a failure metric is raised.


 14. Architecture and public API
  Host agent / framework (framework adapter, Python; P0 for one framework)
          |
  Python API (asyncio): deadlines, cancellation, concurrency limits
          |                                         ^
          v                                         | DispatchPermit (single-use)
  Adapters (Python): Python callable | MCP SDK v2 | (P1) fixed HTTP
          |                                         ^
  =========== PyO3 boundary: strict JSON in, typed errors out, GIL released ===========
          v                                         |
  RUST CORE (synchronous, no unsafe):
    Registry + JSON Schema validation + JCS canonicalization + 3 hashes
    Unresolved-action guard -> Drift policy -> Policy + Approval verification
    State machine + retry decisions -> Journal (SQLite, durable DISPATCHING)
    Audit event construction + redaction

  from tool_runtime import (Runtime, ToolContract, InvocationContext, Effect,
                            FailureSemantics, RetryPolicy, SQLiteJournal)

  runtime = Runtime(journal=SQLiteJournal("tool_runtime.db"), strict=True)

  runtime.register(
      contract=ToolContract(
          id="billing.refund",
          effect=Effect.WRITE,
          failure_semantics=FailureSemantics.UNKNOWN,                 # default, shown for clarity
          input_schema=refund_schema,
          retry_policy=RetryPolicy.NEVER_AFTER_UNKNOWN,
          scope_key_fn=lambda a: a["invoice_id"],
          max_output_bytes=64_000,
      ),
      executor=billing_client.refund,
  )

  result = await runtime.invoke(
      tool_id="billing.refund",
      arguments={"invoice_id": "inv_123", "amount": 2500},
      context=InvocationContext(principal_id="user_42", agent_id="support_agent",
                                 tenant_id="tenant_a", intent_id="run7:step3"),
  )

  # approval path: result.state == "AWAITING_APPROVAL"
  # result = await runtime.resume(result.invocation_id, approval_token, arguments, deadline=...)
  # unknown path:   runtime.resolve(result.unresolved_record_id, "NOT_APPLIED", actor="ops_17")

 14.1 ExecutionResult
  ExecutionResult(
      invocation_id, state, evidence,
      outcome_certainty,          # CONFIRMED_SUCCESS | CONFIRMED_NO_EFFECT | REPORTED_FAILURE | UNKNOWN
      value, output_withheld, withheld_reason,
      error,                      # normalized: TransportLost, Timeout, RemoteToolError, ...
      retry_decision, do_not_retry, model_message,   # short, model-safe text
      approval_request, unresolved_record_id, audit_event_id,
  )

 14.2 Framework adapter requirements (P0, one framework)
 Chosen after Gate B from the candidates (Pydantic AI, OpenAI Agents SDK). Hook points have not been verified in
 this review. The adapter must: route every tool call through the runtime; convert UNKNOWN and
 FAILED_REPORTED-with-unknown-effect into the framework's non-retryable or escalation mechanism where one
 exists; where none exists, return the model_message tool result and rely on the unresolved-action guard to block


Tool Execution Contract Runtime - PRD v1.1 - Final                                                                       Page 9
 replays. It must not catch and retry runtime results.

 14.3 Rust / Python responsibility split
 Component                                                          Language         Reason

 Registry, schema validation, JCS canonicalization, three hashes    Rust             Deterministic, shared across bindings, fuzzable.

 State machine, retry decisions, unresolved-action guard, journal   Rust             Single source of truth for execution semantics.

 Policy allowlist, approval verification, redaction, audit event    Rust             Security-critical; keys never leave native
 construction                                                                        memory.

 Public API, asyncio integration, deadlines, cancellation,          Python           The event loop owns time and task lifetimes.
 concurrency limits

 Python callable executor (thread or process workers)               Python           It must call Python code.

 MCP adapter                                                        Python           Official MCP Python SDK; not reimplemented.

 Framework adapter, audit sinks, OpenTelemetry                      Python           Ecosystem integration.


 14.4 Rust workspace layout
     tool-runtime/
       Cargo.toml (workspace, two crates)   pyproject.toml (maturin)   LICENSE docs/ examples/
       crates/core/src/    contract.rs schema.rs canonical.rs fingerprint.rs state.rs retry.rs
                           guard.rs policy.rs approval.rs audit.rs error.rs journal/{mod,sqlite,memory}.rs
       crates/pybind/src/ lib.rs    (PyO3 module _native)
       python/tool_runtime/ __init__.py runtime.py context.py executors.py
                            adapters/{python,mcp}.py integrations/<framework>.py
       reference/          pure-Python reference implementation (test vectors and baseline only; not shipped)
       tests/              unit/ integration/ security/ fault_injection/ conformance/ ffi/ benchmarks/

 14.5 FFI requirements
     • Core crate: synchronous, no global mutable state, Runtime handle is Send and Sync, forbids unsafe code.
     • Bindings: PyO3 with maturin; stable-ABI (abi3) wheels at the minimum Python version determined from the MCP
       SDK's requirement; free-threaded Python builds are not claimed in v1.
     • GIL: released for journal I/O, hashing, and validation of large inputs; never held across a durable commit.
     • Boundary data: arguments cross as strict JSON bytes (reject NaN, Infinity, duplicate keys, and integers outside
       the IEEE-754 safe range unless supplied as strings), one serialization per call, with crossing overhead measured
       and published.
     • Typed errors: a Rust error enum maps to a Python exception hierarchy with stable codes; no stringly-typed
       errors.
     • Panics: release builds use panic=unwind; every entry point catches panics and converts them to a typed
       PanicContained error. Before DISPATCHING it fails closed (DENIED). After DISPATCHING it yields
       UNKNOWN_AFTER_DISPATCH. Never abort the host process.
     • DispatchPermit: an opaque Rust object, not constructible from Python, issued only after DISPATCHING is
       durable, single-use and bound to the invocation_id. Supported adapters require it, and the conformance suite
       verifies this. It prevents accidental bypass; it is not a sandbox against malicious Python code in the same process.
     • Wheel matrix (claimed platforms, to be finalized): Linux x86_64 and aarch64 (manylinux and musllinux),
       macOS arm64 and x86_64, Windows x86_64; sdist for others. Each wheel passes clean-install and integration
       tests.
     • Toolchain: pinned Rust MSRV policy; Cargo.lock committed; crate versions are chosen at implementation time,
       not fixed in this document.


 15. Testing, acceptance criteria, and benchmarks
 15.1 Mandatory fault-injection scenarios
 #       Scenario                                                              Expected result

 1       Server completes a write and drops the response                       UNKNOWN_AFTER_DISPATCH, DENY_RETRY,
                                                                               guard record

 2       Server receives request, never responds                               Deadline then UNKNOWN_AFTER_DISPATCH




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                Page 10
 #       Scenario                                                              Expected result

 3       Client disconnect before dispatch                                     FAILED_PRE_DISPATCH or
                                                                               CANCELLED_PRE_DISPATCH; no journal
                                                                               DISPATCHING

 4       Client disconnect after dispatch                                      UNKNOWN or CANCELLED_AFTER_DISPATCH;
                                                                               guard record

 5       Policy service fails or times out                                     DENIED; adapter never invoked

 6       Structural drift between registration and call                        REJECT policy blocks dispatch

 7       Semantic drift (description and annotation flip)                      REQUIRE_REVIEW blocks dispatch; diff produced

 8       Unauthorized invocation with a valid schema                           DENIED; adapter never invoked

 9       Approval token replay, modified arguments, expired, other tenant or   All rejected; nonce single-use
         principal

 10      Output over limit after WRITE (complete and cut stream)               SUCCEEDED or UNKNOWN with output_withheld;
                                                                               never FAILED

 11      Sensitive fields and canary secrets in arguments, headers, errors,    No canary in any audit event, journal row, or log
         output

 12      Concurrent calls exceed bounded queue                                 Explicit overload error; no unbounded growth

 13      Sync Python callable outlives caller timeout                          UNKNOWN; worker slot still counted; no false claim of
                                                                               stopped side effects

 14      MCP connection failure during shutdown                                No orphaned tasks; in-flight calls become UNKNOWN

 15      Process kill after DISPATCHING journaled, then restart                Record recovered as
                                                                               UNKNOWN_AFTER_DISPATCH; guard blocks replay

 16      Model re-plan: reworded arguments for the same scope after an         DENIED UNRESOLVED_PRIOR_ACTION; adapter
         unknown                                                               never invoked

 17      Remote isError after a partial effect (failure_semantics UNKNOWN)     FAILED_REPORTED, DENY_RETRY, guard record

 18      Audit or journal sink failure before dispatch                         Effectful: no dispatch. Read-only: best-effort

 19      Legacy 2025-11-25 server via SDK fallback                             Same state semantics; protocol_version recorded

 20      Server returns input-required (MRTR) when none advertised             FAILED_REPORTED,
                                                                               UNSUPPORTED_INPUT_REQUEST

 21      Injected Rust panic before and after DISPATCHING                      Before: DENIED, fail closed. After:
                                                                               UNKNOWN_AFTER_DISPATCH. Host process
                                                                               survives

 22      Many Python threads and tasks call the core concurrently              No data race, deadlock, or lost journal record; counts
                                                                               consistent

 23      Journal disk full, locked, or read-only                               Effectful: no dispatch (fail closed). Typed error surfaced

 24      Adapter without a DispatchPermit attempts to finalize                 Core refuses; invocation marked failed with reason


 15.2 Hard acceptance criteria (falsifiable)
     • In the fault suite, adapter invocation counters stay at zero for every DENIED, REJECTED_INVALID,
       AWAITING_APPROVAL, and guard-blocked case.
     • In every injected unknown-outcome case, no second dispatch to the target occurs without an explicit resolve() or
       provider-enforced same-key retry.
     • UNKNOWN_AFTER_DISPATCH is never returned or logged as a failure category without the unknown flag.
     • Canary secrets injected into arguments, headers, error text, and tool output appear in zero audit events, journal
       rows, and log lines.
     • Kill -9 at every journal step recovers to a consistent state with no lost DISPATCHING record.
     • All adapters pass the same conformance suite for authorization, state mapping, and limits.
     • Fingerprints are byte-identical across processes, platforms, key orderings, and between the Rust core and the
       Python reference implementation for a published test-vector set.
     • No panic crosses the FFI boundary in the 10,000-case panic-injection and fuzz runs; the host process never
       aborts.
     • The event loop is never blocked longer than the documented threshold during journal commits under load.


Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                 Page 11
  • The core crate contains no unsafe code; all wheels in the claimed matrix pass clean-install and integration tests.
  • Under 10x overload, queue depth, task count, and memory stay within configured bounds.
  • Cancellation and timeout behavior per adapter is documented, and each documented statement has a test.

 15.3 Performance targets (validate, do not advertise)
  • Ceiling: p95 below 2 ms for local validation, drift check, guard check, and policy evaluation with 1,000 registered
     tools on documented reference hardware, including FFI crossing and excluding the durable journal commit, which
     is reported separately. The Rust core is expected to land well below the ceiling; publish measured numbers, not
     expectations.
  • Report separately: FFI crossing overhead per call, JSON serialization cost, effectful-path latency with synchronous
     commit, and throughput under concurrency.
  • No material event-loop blocking; bounded memory under sustained concurrency.
  • Do not claim faster network-bound tool calls. Do not attribute differences between an in-process library and a
     remote gateway to implementation language.

 15.4 Benchmark plan
 Compare equivalent topologies only: the Python reference implementation (baseline); direct official MCP SDK; the
 chosen framework with and without the adapter; one gateway; an existing idempotency or contract library from 1.3;
 and this runtime. Measure local overhead (p50, p95), throughput under concurrency, memory, fingerprint throughput,
 duplicate dispatches under fault injection, drift detection, and unauthorized-dispatch prevention. Publish scripts and
 raw results.


 16. MVP scope and effort
 v0.1 delivers every P0 item in Section 4. Excluded: standalone gateway, virtual MCP server, OpenAPI ingestion,
 semantic or vector discovery, dashboard, OAuth broker, distributed or multi-replica deduplication, workflow engine,
 shell or stdio execution, plugin marketplace, Rust MCP client, Node and Go bindings.
 Effort estimate: 360-535 focused engineering hours (estimate, not measured; assumes an engineer already
 proficient in Rust and PyO3; includes the Rust core, bindings, wheel matrix, journal, guard, framework adapter, full
 fault and FFI suite, and external integrations). Re-baseline after Phase 2.

 Phase                                           Hours       Deliverable

 0. Validation (Gates A, B)                      20-30       8-12 interviews; reference implementations; landscape comparison.
                                                             Calendar time exceeds hours.

 1. Rust core                                    90-130      Contracts, schema validation, JCS and three hashes, state machine,
                                                             policy and approval, guard, SQLite journal, audit construction.

 2. Bindings and wheels skeleton                 35-55       PyO3 module, DispatchPermit, typed errors, panic containment,
                                                             asyncio integration, first wheel matrix in CI (Gate D).

 3. Python adapter and limits                    30-45       Sync and async execution, deadlines, cancellation, concurrency, output
                                                             limits.

 4. MCP adapter                                  45-70       SDK v2 integration, discovery, drift timing, negotiation and fallback,
                                                             evidence table, input-required handling.

 5. Framework adapter                            20-30       One framework, chosen after Gate B.

 6. Fault, security, and FFI suite               55-80       Scenarios 1-24, canary tests, kill-recovery, fuzzing, property tests,
                                                             concurrency stress, conformance suite.

 7. Packaging, docs, benchmarks                  45-65       Full wheel matrix, signing, CI, threat model, limitation docs,
                                                             benchmarks including the Python reference baseline.

 8. External integrations, RC (Gate C)           20-30       Three independent integrations, fixes, release review.

 Total                                           360-535

 Suggested sequencing: build the walking skeleton first (state machine, journal, bindings, one Python tool, wheels in CI) so Gate
 D is decided in the first weeks, then the fault suite, then Gate C trials on Python tools before investing in the MCP adapter.


 17. Release criteria



Tool Execution Contract Runtime - PRD v1.1 - Final                                                                              Page 12
  • Documented and CI-tested Python versions and platforms; wheels for every claimed platform pass clean-install
      and integration tests; no claimed platform is source-build-only without saying so.
  •   Panic-injection, fuzzing, and cross-language vector suites green; core crate free of unsafe code.
  •   Reproducible benchmark suite with raw results published.
  •   Threat model and security documentation; no known critical issues.
  •   Documented limitations: no exactly-once, no remote rollback on cancellation, no multi-replica deduplication,
      fingerprints do not prove server integrity, framework hook coverage.
  • Stable, documented state and error definitions and evidence tables.
  • Three independent external integrations (Gate C).
  • License and dependency review; SBOM; trusted publishing configured.


 18. Risks and open questions
 Risk / question                                                           Mitigation or owner

 Existing projects (1.3) already cover the core; durable-execution         Gate B with explicit comparison; fall back to upstream
 engines cover recovery.                                                   contribution.

 Framework hooks may not permit true non-retryable signaling.              Guard provides enforcement independent of the framework;
                                                                           verify hooks in Gate B.

 Developers will not classify effects and failure semantics.               Default UNKNOWN is safe but noisy; provide a review CLI
                                                                           that proposes classifications from annotations without trusting
                                                                           them.

 Guard scope too coarse blocks legitimate work.                            scope_key_fn; documented default; resolve() ergonomics
                                                                           tested in Gate C.

 MCP spec details (exact error codes, cache field names, MRTR shape)       Verify each against the 2026-07-28 spec text during Phase 3
 not verified field by field here.                                         before encoding in evidence tables.

 Wheel matrix breaks (musl, Windows, aarch64) or PyO3 changes force        Build wheels from week one (Gate D); reduce the claimed
 rework.                                                                   matrix rather than ship untested platforms; pin and track
                                                                           PyO3.

 Two-language codebase narrows contributors and slows iteration on         Keep the core small and well documented; Python reference
 semantics.                                                                implementation and shared test vectors let contributors
                                                                           change semantics with confidence.

 FFI boundary hides bugs (cancellation, GIL, panics, serialization edge    Dedicated FFI test suite, strict JSON boundary, panic
 cases).                                                                   injection, concurrency stress.

 Name collision or confusion with adjacent projects.                       Rename before first public release.

 Multi-replica deployments will expect cross-process deduplication.        State plainly it is P2; design journal interface for shared
                                                                           backends now.



 19. Validation gates with thresholds and kill criteria
 Thresholds are fixed before data is collected, to prevent rationalizing a pass.

 Gate     Question and method                                    Proceed if                                  Stop or pivot if

 A        Is the problem real? Interview 8-12 engineers who      At least 5 report a real duplicate-effect   Fewer than 3 report incidents.
          run production agents; ask them to show actual         or ambiguous-timeout incident AND at
          incidents and current mitigations. Do not ask          least 3 say their mitigation is bespoke
          whether they like this product.                        or inadequate.

 B        Is it unsolved? Implement the six core requirements    At least 3 of the 6 requirements are not    One existing option covers 5
          (ambiguous state, crash-safe journal, trusted effect   met by any single existing option           or more of 6: contribute
          and authz across MCP and Python, approval              without more than one day of custom         upstream.
          binding, drift detection, model-level replay guard)    glue.
          with the framework candidates, direct MCP SDK,
          one gateway, Dataoad, tool-once, latch, and one
          durable-execution engine.

 C        Is a separate library valuable? Three independent      Each integrates within one working day      Integration needs framework
          developers integrate without changing their            and at least 2 would keep it in             changes or tool rewrites.
          framework or tools.                                    production.




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                       Page 13
 Gate     Question and method                                     Proceed if                                Stop or pivot if

 D        Is the Rust delivery sound? Build the walking           Wheels build and pass clean-install       Matrix cannot be kept green
          skeleton (state machine, journal, bindings, one tool)   and integration tests on every claimed    after about 40 extra hours:
          with the wheel matrix in CI before further feature      platform; FFI-inclusive local p95 is      shrink the claimed platforms.
          work.                                                   below 2 ms at 1,000 tools; event-loop     Do not fall back silently to
                                                                  stall and panic-containment tests pass.   untested builds.

 E        Which form do users want: library, gateway, or          A clear majority of Gate C participants   They prefer framework-native
          upstream framework PRs?                                 prefer the library form.                  features: pursue upstream
                                                                                                            PRs.




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                                  Page 14
 Appendix A. Design decisions and the defects they address
 #      Defect addressed                                                         Severity   Where specified

 1      Labelled "Validated draft (Gate A/B ready)" although no gate has         High       Relabelled; thresholds added (Section 19).
        run.

 2      No durable journal: a crash between dispatch and response loses          Critical   Journal, DISPATCHING state, startup
        the call, so the central guarantee holds only while the process lives.              recovery (5.4, 7, 13).

 3      isError:true mapped to FAILED_DEFINITE; a tool can fail after a          Critical   FAILED_REPORTED plus
        partial effect.                                                                     failure_semantics (5.1, 8).

 4      FAILED_DEFINITE used for both remote failures and pre-dispatch           High       FAILED_PRE_DISPATCH with evidence,
        rejection.                                                                          REJECTED_INVALID (5.4).

 5      Model-level replay prevention claimed at P0 with no mechanism;           High       Unresolved-action guard; one adapter at P0
        framework adapters at P1.                                                           (5.5, 14.2).

 6      Semantic drift defaulted to accept-with-audit although descriptions      High       REQUIRE_REVIEW default (10).
        are model-visible.

 7      Local effect classification inside the structural fingerprint makes      Medium     Three hashes (10).
        local edits look like server drift.

 8      Approval binding lacks principal, tenant, expiry, single use; approval   High       5.3, 13.
        wait conflicts with the absolute deadline.

 9      MCP 2026-07-28 consequences not analysed: MRTR, Tasks,                   High       Section 11.
        resumption removal, cache metadata, fallback, SDK pinning.

 10     Idempotency key generation and delivery unspecified; UNKNOWN             High       Section 9, 5.1.
        effect not treated as effectful.

 11     No audit delivery semantics, no pre-dispatch event, no keyed             Medium     5.6, 13.
        argument hash.

 12     Initial 54-hour estimate omitted the journal, guard, framework           High       360-535 hours with the Rust core (16).
        adapter, full fault suite, and external integrations.

 14     Gates had no thresholds or kill criteria.                                Medium     Section 19.

 15     "output_truncated" suggests partial data is passed on; withheld is       Medium     output_withheld (8, 12.2).
        safer.

 16     Competitive landscape not examined; novelty implied.                     High       Section 1.3.

 17     Concurrency and bounds fine in-process, but multi-replica                Low        Stated as P2 limitation (13, 17).
        deduplication not mentioned as a limit.




Tool Execution Contract Runtime - PRD v1.1 - Final                                                                              Page 15
