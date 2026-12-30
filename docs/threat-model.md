# Threat model for the current development build

This document describes boundaries exercised by the current code and tests. It is not a security certification or permission to use the repository for production tool execution.

## Assets and trust boundaries

The host owns principal, agent, and tenant identity, policy and approval actors, contract registration, scope functions, target callables, MCP endpoint and credential configuration, the persistent root key, and the audit sink. `HostContext.correlation_id` is an optional host-supplied policy hint, not an authority field. Model tool arguments, tool metadata, MCP annotations, provider responses, exception text, and framework tool calls are untrusted. Python adapters can request dispatch only through a single-use Rust permit after the core commits `DISPATCHING` to SQLite.

The Rust core owns canonical argument admission, contract hashes, final policy checks, approval binding, outcome and retry classification, and the unresolved-action guard. PyO3 converts types and contains native panics. Python schedules disk-touching native work off the event loop. A local SQLite journal and encrypted audit spool are single-host trust boundaries; there is no multi-replica deduplication claim.

## Threats and controls

| Threat | Current control and validation boundary |
| --- | --- |
| Model forges identity, correlation, or approval | Trusted host context and authenticated approver are supplied outside model arguments; final core policy and bound single-use token are checked before dispatch. |
| Ambiguous effectful result is replayed | Unknown and uncertain reported failures retain no-retry metadata and an unresolved-action guard until authenticated resolution. A provider-enforced idempotency retry is limited to the same invocation and declared window. |
| Journal or permit failure allows a target write | Effectful dispatch requires a durable `DISPATCHING` record followed by a matching single-use permit; journal failure before commit yields no target call. |
| Sensitive data leaks through diagnostics | Audit and journal use redacted metadata and HMACs; public errors carry a closed category and stable code. Canary tests cover arguments, headers, exceptions, output, and correlation. The host still receives successful permitted output as `value` and must handle it securely. |
| Framework bypasses guarded tools | The opt-in guarded Pydantic agent rejects additional executable tools and routes parsed executable calls through `Runtime.invoke`. Pydantic may reject malformed JSON before its tool hook, and a provider-supplied parsed dict cannot be checked against original unavailable bytes. |
| MCP endpoint or gateway crosses the network boundary | Runtime MCP production endpoints require host-configured allowlisted HTTPS through the official SDK; loopback HTTP is limited to tests. MCPHub benchmark topology, if run, is a loopback fixture and does not establish production gateway safety. |

## Residual risks and evidence limits

The current local tests and historical platform wheel runs do not prove provider behavior, independent adoption, Gates C or E, or release packaging. A constructed `audit_event_id` does not prove external delivery. A cancelled local coroutine cannot roll back an already reached target. Benchmark targets and comparators must run with fake credentials and loopback fixtures; unsupported controls in third-party comparators must be marked unsupported, never treated as equivalent safety behavior. No telemetry sends data externally.
