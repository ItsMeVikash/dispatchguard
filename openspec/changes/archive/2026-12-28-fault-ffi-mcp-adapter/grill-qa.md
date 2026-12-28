# Locked decisions — callable fault and FFI hardening

The proposal, design, specs, and tasks for this change must use these answers. Questions are resolved one at a time; implementation has not begun.

## Q1. Scope against PRD §15.1 (superseded)

**Initial answer:** Cover callable and Rust core fault/FFI evidence only. The owner then explicitly expanded the scope to include the full executable MCP suite; the initial answer is superseded.

## Q2. Executable MCP scope

**Decision:** Build the official-SDK MCP adapter and the full executable MCP fault/conformance suite in this change. Work must be sequenced so Step 5 callable/core evidence is completed before Step 6 adapter implementation. The change was renamed `fault-ffi-mcp-adapter` before artifacts were drafted to reflect the expanded scope.

## Q3. Contract drift

**Decision:** Include FR-016 structural, semantic, and local contract drift policy and review in this change. The MCP adapter must not call a rediscovered tool under an unreviewed changed contract.

## Q4. MCP retry and idempotency

**Decision:** Implement the full FR-007 MCP transport retry matrix and provider-enforced idempotency handling in this change, including same-key and window constraints. This expands the core and adapter security surface beyond fault evidence alone.

## Q5. Audit delivery

**Decision:** Include FR-011 audit delivery, bounded local spool, pre-dispatch fail-closed behavior for effectful tools, post-dispatch failure behavior, and corresponding callable/MCP fault tests in this change.

## Q6. Trusted MCP registration

**Decision:** Use trusted per-server registration with an allowlisted HTTPS endpoint, credential provider, tenant scope, and drift/retry policy. Discovery produces ToolContracts. Model arguments cannot choose endpoints or credentials. Loopback HTTP is test-only.

## Q7. AGENTS.md network rule conflict

**Decision:** The owner authorized revising AGENTS.md §9 to permit only host-configured, allowlisted HTTPS through the official MCP Python SDK, with loopback HTTP for tests. Shell execution and stdio MCP server installation remain prohibited. The rule was revised before the MCP proposal is finalized.

## Q8. Endpoint redirection and proxies

**Decision:** Reject redirects, validate the configured HTTPS origin before every SDK connection, and allow proxy use only through explicit trusted host configuration. Environment proxy overrides are not implicit.

## Q9. Audit spool guarantee

**Decision:** Use an encrypted-at-rest, size-capped per-runtime local spool with explicit trusted host drain/ack and no raw arguments or results. Effectful dispatch fails closed if the required pre-dispatch audit event cannot be durably recorded. Post-dispatch delivery failure does not alter the execution outcome and raises a local health signal. The encryption/key and transaction boundaries require an ADR.

## Q10. Drift review authority

**Decision:** Use a trusted per-tool, tenant-scoped reviewer allowlist. `Runtime.review` must atomically pin the exact observed three hashes with an audit event. A newer change after diff requires another review; model input and MCP annotations have no review authority.

## Q11. Full fault campaign placement

**Decision:** Run the 10,000-case panic/fuzz campaign and kill-at-every-journal-step suite as reproducible dedicated local or CI gates before archive. Keep a smaller panic smoke test in each normal Linux/macOS/Windows wheel job.

## Q12. Audit/journal atomicity

**Decision:** Commit the effectful pre-dispatch audit event and `DISPATCHING` row atomically in one SQLite transaction. Encrypt the audit payload with a Rust-derived purpose key. Post-dispatch audit delivery failure uses the bounded spool without changing the observed execution outcome.

## Q13. Audit encryption key lifecycle

**Decision:** Derive a distinct audit-encryption key from the existing host root key. Require the same key ID across restart so queued events remain decryptable. Audit key rotation and migration are deferred to a later change.

## Q14. Trusted idempotency identity

**Decision:** Add optional host-supplied `intent_id` and `session_id` to `HostContext`; model input cannot set them. Rust derives the idempotency key per PRD §9, using the documented session/tool/canonical-arguments fallback when intent is absent.

## Q15. Automatic MCP retry

**Decision:** Permit one automatic retry by default only when Rust classifies and authorizes the retry. The adapter must keep all attempts within the original absolute deadline, use a finite host-configured attempt cap and jittered backoff, and reuse the same provider-enforced idempotency key. An ambiguous effectful outcome without that guarantee gets zero retries.

## Q16. Credential provider failure

**Decision:** Run trusted MCP credential-provider work in bounded off-loop workers within the invocation deadline. Timeout, exception, or overload fails closed before dispatch with a redacted result. Credentials flow only into the official SDK request; they do not enter contracts, model arguments, audit, journal, or errors.

## Q17. Stable MCP tool identity

**Decision:** Derive the DispatchGuard tool ID from an immutable trusted server ID and the discovered MCP tool name (`<server-id>/<tool-name>`), rejecting collisions. The URL and credentials do not appear in model-visible IDs; changing the trusted server target must change the local contract hash through a stable trusted source identifier.

## Q18. Durable drift pins

**Decision:** Store approved hash pins and review history durably in the existing single-writer SQLite journal, scoped by tenant and tool. A trusted review compare-and-swaps the observed hashes and writes its audit event atomically, so restart cannot silently forget a review.

## Q19. Same-invocation retry and guard

**Decision:** For an ambiguous effectful MCP attempt, only a core-authorized retry of the *same invocation* may bypass its own unresolved-action guard. It must retain identical canonical arguments and the same provider-enforced key within its declared window. The guard blocks every new invocation until a definitive outcome or authenticated `resolve()`; no adapter may treat a new model call as the same retry.

## Q20. MCP argument-to-header mirroring

**Decision:** A discovered `x-mcp-header` declaration is accepted only if its exact header name and argument path are allowed by trusted per-server configuration. Otherwise registration or refresh fails closed. The SDK performs the protocol encoding; DispatchGuard excludes mirrored values from logs, errors, audit, and journal.

## Q21. Audit encryption format

**Decision:** Pin a v1 XChaCha20-Poly1305 encrypted audit record with a fresh 24-byte random nonce per event, a dedicated Rust-derived 256-bit key, and tenant/event/key-ID associated data. The implementation must verify the chosen crate and transitive dependencies against Rust 1.100 and the license policy.

## Q22. Guard invariant wording

**Decision:** Amend AGENTS.md invariant 3 to explicitly permit only the core-authorized same-invocation, same-key provider-window retry approved in Q19. New invocations remain blocked until `resolve()`. This reconciles the written invariant with the PRD's provider-enforced retry path and ADR-0016.

## Q23. JSON Schema extension profile

**Decision:** The MCP schema profile accepts only a spec-valid `x-mcp-header` keyword at a statically reachable primitive property path after matching the trusted per-server header/path allowlist. The callable schema profile and every other unknown keyword remain rejected under FR-004.

## Q24. MCP wire and model output caps

**Decision:** Enforce separate finite wire-response and model-output byte caps. Stopping an incomplete response stream at the wire cap yields `UNKNOWN_AFTER_DISPATCH` with output withheld; only a fully received definitive result can remain `SUCCEEDED` while its model-visible JSON is withheld for exceeding `max_output_bytes`.

## Q25. Missing trusted session identity

**Decision:** If the host supplies neither `intent_id` nor `session_id`, the FR-007 fallback idempotency derivation uses a random per-Runtime session ID. Identical canonical arguments within one Runtime remain stable, while restart or a separate Runtime gets a separate fallback namespace. This closes the absent-session case left open by PRD §9 without accepting a model-supplied identity.
