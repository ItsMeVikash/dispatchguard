# Public invocation result and trusted context

`Runtime.invoke` and `Runtime.resume` return `InvocationResult`. The Rust core owns its outcome and error classifications; Python exposes them without reclassifying state or retry safety. The fields added under [ADR-0020](adr/0020-public-invocation-result-and-context-contract.md) are host-visible and additive.

| Field | Meaning |
| --- | --- |
| `outcome_certainty` | `CONFIRMED_SUCCESS` for `SUCCEEDED`; `REPORTED_FAILURE` for `FAILED_REPORTED`; `UNKNOWN` for post-dispatch unknown or cancellation; `CONFIRMED_NO_EFFECT` when no target dispatch is proven; `None` while awaiting approval. |
| `evidence` | A core-owned redacted code such as `PROVEN_LOCAL`, `SERVER_REJECTED`, or `TOOL_REPORTED_ERROR`, or `None`. It does not contain provider text. |
| `error` | Immutable `ResultError(category, code)` for a classified execution or validation error, otherwise `None`. The category describes an observation, not whether an effect occurred. |
| `audit_event_id` | ID of the constructed audit event. It does not prove that an external audit sink received it; inspect `audit_health()` and acknowledge drained events separately. |

The version 1 error categories are `InvalidInput`, `LocalExecutionError`, `Timeout`, `TransportLost`, `RemoteToolError`, `OutputUnavailable`, `InternalError`, and `Other`. `code` is an existing core reason code or `None`. An unreviewed safe code falls back to `Other`. Neither field includes raw exceptions, arguments, results, headers, or credentials.

`REPORTED_FAILURE` can have `effect_uncertain=True`, `do_not_retry=True`, and an unresolved-action guard. `UNKNOWN` remains distinct from failure and retains `unknown=True`. The host must reconcile an unresolved effectful action before issuing a new matching `(tenant_id, tool_id, scope_key)` call. Approval is host authenticated and bound to the original invocation; a pending approval has no completed outcome. No result field promises exactly-once execution or remote rollback after cancellation.

`HostContext` accepts an optional trailing `correlation_id`. The host supplies it from trusted request context, and policy callbacks can inspect it. It is not identity, approval, idempotency, or dispatch authority. The core rejects an empty ID, control characters, or more than 256 UTF-8 bytes at policy admission. The ID is excluded from audit, journal, approval binding, provider keys, and Pydantic model-visible tool results. Do not copy model-supplied values into it.

The Pydantic AI adapter still exposes only its fixed, bounded model-facing state, uncertainty, no-retry flag, message, and permitted value. Host callers can inspect these additional fields on direct `InvocationResult` values.
