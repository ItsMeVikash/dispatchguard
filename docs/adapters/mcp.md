# MCP adapter: local implementation profile

The host-facing result now exposes the core's redacted `evidence` and `outcome_certainty` directly, plus a normalized error category and constructed audit event ID; see the [public result contract](../public-result-contract.md). The transport evidence labels in the table below are adapter inputs; the result's stable core codes include `PROVEN_LOCAL`, `SERVER_REJECTED`, and `TOOL_REPORTED_ERROR`. `isError` remains `FAILED_REPORTED`, and that report can have uncertain effect.

The MCP adapter was implemented in the `fault-ffi-mcp-adapter` OpenSpec change. It uses the official Python `mcp` SDK over a host-configured HTTPS endpoint. Each discovered tool gets a Rust-validated `ToolContract`; an authenticated reviewer must pin its three hashes before dispatch. The core writes encrypted pre-dispatch audit evidence and `DISPATCHING` before the SDK can send `tools/call`.

## Transport evidence table

| Observed event | Core evidence | Result | Retry boundary |
| --- | --- | --- | --- |
| Proven local failure before a `tools/call` request reaches the transport | `PROVEN_LOCAL_BEFORE_WRITE` | `FAILED_PRE_DISPATCH` | Only if the trusted retry policy allows it. |
| HTTP 401 or 403 from the configured endpoint, or an SDK-typed protocol code `-32020` or `-32601` with HTTP status below 500 | `VERIFIED_SERVER_REJECTION` | `FAILED_PRE_DISPATCH` | Denied. Other codes and statuses stay conservative. |
| HTTP 5xx, transport interruption after a possible write, or an unlisted protocol error | `HTTP_STATUS`, `TRANSPORT_INTERRUPTED`, or `UNLISTED_PROTOCOL_ERROR` | `UNKNOWN_AFTER_DISPATCH` | Effectful calls require the same invocation, same key, and provider-enforced window; new calls remain guarded. |
| Response cut by the finite wire cap before completion | `INCOMPLETE_WIRE_LIMIT` | `UNKNOWN_AFTER_DISPATCH`, output withheld | Same effectful retry rule. |
| Complete tool result with `isError=true` | `TOOL_ERROR` | `FAILED_REPORTED` | Unknown failure semantics can still be effectful; core decides. |
| Complete tool result with `isError=false` | `TOOL_SUCCESS` | `SUCCEEDED` | No retry. |
| Unexpected input-required result | `UNEXPECTED_INPUT_REQUIRED` | `FAILED_REPORTED` | Denied; v1 does not advertise elicitation or sampling. |
| Caller cancellation or deadline after durable dispatch | `CALLER_CANCELLED` or `CALLER_TIMEOUT` | `CANCELLED_AFTER_DISPATCH` or `UNKNOWN_AFTER_DISPATCH`, with `unknown=true` | Denied automatically. Local cancellation cannot roll back a remote effect. |

The first two rows require actual pre-write or server-rejection proof. Exception text, an HTTP 5xx, and an incomplete response are never proof of no effect. The adapter sends only typed evidence into Rust; raw SDK exceptions and credentials stay out of audit and journal records. MCP `isError` never means definite no-effect.

## Trusted host controls

`McpServerConfig` supplies the endpoint, immutable server ID, tenant, credential provider, reviewer allowlist, drift policy, optional per-tool effect and retry declarations, and finite wire cap. Model arguments cannot select an endpoint, credential, approver, intent, or session. SDK redirects are refused, environment proxy settings are ignored, and an explicit proxy must be configured by the host. Loopback HTTP is available only to adapter transport tests.

The default SDK `auto` mode first attempts the 2026-07-28 stateless discovery path and may fall back to the legacy `initialize` path when `allow_legacy=True`; `allow_legacy=False` requests only the modern path. The negotiated version is recorded in MCP audit events. Legacy operation still uses the same permit and evidence boundary. Local modern and legacy transport fault tests pass with MCP SDK 2.0.0 and 2.4.0. The [three-platform wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52239490512) passed the full Python suite with both SDK versions on commit `863ff9a`.

`Runtime.register_mcp_server` discovers tools and records observed hashes. A trusted host reads `Runtime.observed_mcp_pin(tool_id)` and calls `Runtime.review(tool_id, reviewer_context, expected_pin, observed_pin)` to create the initial durable pin or approve a later exact change. `Runtime.diff(tool_id, tenant_id)` reports a redacted structural, semantic, and local comparison. A refreshed definition that differs from its pin is denied before dispatch. Destructive tools refresh before every call; the cache also expires according to the shorter of the configured and server-advertised TTL. A server can still change its behavior after a definition check; the local pin does not attest to provider behavior.

The core derives a provider delivery key from trusted intent or session context and canonical arguments. The adapter injects it by the declared `HEADER`, `META`, or `ARGUMENT` route, and the core may authorize one bounded retry by default within the original deadline. Provider-enforced idempotency is a provider assertion, not an exactly-once guarantee. No cross-process or multi-replica deduplication is claimed. An unresolved effectful action blocks all new invocations of the same tenant, tool, and scope until trusted resolution.

The finite wire cap measures the HTTP tool response stream; the separate model-output cap measures complete compact JSON. If the wire cap stops an incomplete response, certainty remains unknown. If a complete successful response exceeds the model cap, the result remains `SUCCEEDED` with its value withheld.

This document is an implementation record, not a production-readiness claim. The archived OpenSpec task record and [validation record](../validation.md) give the cross-platform and conformance evidence.

The release-packaging change configures both official SDK versions, `mcp==2.0.0` and `mcp==2.4.0`, in normal CPython 3.11–3.15 clean-install cells on the three wheel OS targets. The expanded cells have not yet passed for the updated binary. The bounded optional dependency range and the transport evidence table above remain unchanged; a future pin adjustment requires renewed transport, fault, security, and conformance evidence.
