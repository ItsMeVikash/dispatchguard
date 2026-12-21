# Trusted policy and approval (FR-005)

`Runtime.register` accepts an optional trusted Python policy callback. The core validates arguments and enforces `allowed_principals` before calling it. The callback receives a `HostContext`, the registered `ToolContract`, validated arguments, and bounded trusted metadata. It must return exactly `"ALLOW"`, `"DENY"`, or `"REQUIRE_APPROVAL"`. A callback exception, invalid return, timeout, or exhausted worker capacity yields a redacted `DENIED` result without dispatch. Allowlist-only registrations continue to work without a callback.

```python
def policy(context, contract, arguments, metadata):
    return "REQUIRE_APPROVAL" if arguments["amount"] > 100 else "ALLOW"

runtime.register(
    contract, transfer, allowed_principals={"alice"}, policy=policy,
    policy_version="transfer-policy-v1", allowed_approvers={"tenant-a": {"ops"}},
)
pending = await runtime.invoke(
    "transfer", {"amount": 150}, HostContext("alice", "agent", "tenant-a")
)
if pending.state == "AWAITING_APPROVAL":
    # Authenticate the human approver in the host before this call.
    token = await runtime.issue_approval(
        pending.invocation_id, HostContext("ops", "review-ui", "tenant-a")
    )
    result = await runtime.resume(
        pending.invocation_id, token, {"amount": 150},
        HostContext("alice", "agent", "tenant-a"),
    )
```

`ApprovalRequest` is immutable and contains IDs, three contract hashes, an argument HMAC, policy version, and expiry. It contains no raw arguments or token. Pending requests live only in Rust memory; restart loses them. A valid token is required on every resume, even if policy now allows the call. Replay, modified arguments, changed identity, stale policy or contract, and invalid tokens return `DENIED` with `INVALID_APPROVAL`; an expired pending request returns `APPROVAL_EXPIRED`. The host must resubmit the original arguments and trusted context. Approval time is separate from any future execution deadline.

Ordinary allowlist, policy, and unresolved-action denials now return `InvocationResult(state="DENIED")`, with a redacted `reason_code`; older code that catches `DispatchDeniedError` for these outcomes must inspect the result instead. Typed exceptions remain for programmer, storage, and host callback failures. `issue_approval` assumes the host authenticated the approver; it also checks the configured per-tool, tenant-scoped approver rule. Model input must not choose the approver, principal, policy version, or trusted metadata.

Defaults: 250 ms callback timeout and four concurrent callback slots per registration. The timeout is configurable from 1 to 10,000 ms and capacity from 1 to 32. Workers are shared by policy registrations in one runtime and grow only up to the largest configured capacity, capped at 32. A timed-out callback may continue running in its bounded slot; a late result cannot authorize dispatch. Trusted metadata is limited to 16 KiB and JSON depth 64. The approval lifetime defaults to 300 seconds, configurable from 1 to 900 seconds on `Runtime` creation. At most 4,096 pending requests are retained per runtime; expired entries are pruned when a new request enters. Tokens are capped at 16 KiB. These are safety limits for the local slice, not claims of sustained throughput or fairness.

The [C4 view](architecture/c4-policy-approval.md), [ADR-0011](adr/0011-bounded-python-policy-callback.md), [ADR-0012](adr/0012-single-use-approval-binding.md), and [behavioral spec](../openspec/changes/trusted-policy-approval-binding/specs/trusted-policy-approval/spec.md) define the boundaries and exact token format.
