## ADDED Requirements

### Requirement: Approval and policy remain current across callable admission

A preflight policy decision SHALL never replace the final core authorization check. The core SHALL recheck the trusted principal allowlist, unresolved-action guard, current policy, and approval binding after admission and immediately before durable dispatch. Pending approval SHALL hold no callable slot. `resume()` SHALL use a fresh deadline and obtain a new admission lease before atomic nonce use and `DISPATCHING`; invalid, expired, replayed, cross-tenant, or modified-argument tokens SHALL issue no permit or target call.

#### Scenario: Approval waits without capacity
- **WHEN** a valid call requires approval and the host has not resumed it
- **THEN** the result is `AWAITING_APPROVAL` with no dispatch row, permit, admission slot, or target invocation

#### Scenario: Approved resume enters new admission
- **WHEN** a valid pending request is resumed with its bound token, original arguments, trusted context, and fresh deadline
- **THEN** it acquires capacity before the core atomically uses the nonce and writes `DISPATCHING`

#### Scenario: Approval token cannot bypass final policy
- **WHEN** a valid pending token reaches the final check after current policy changes to `DENY`
- **THEN** the result is `DENIED`, pending approval terminates, and the target invocation count is zero

#### Scenario: Final policy newly requires approval
- **WHEN** preflight allowed a call but current policy returns `REQUIRE_APPROVAL` after the call acquires an admission lease
- **THEN** the result is `AWAITING_APPROVAL`, the lease is released, and no dispatch row, permit, or target invocation exists

#### Scenario: Replayed or modified token cannot queue a target
- **WHEN** a replayed token or token with modified arguments is submitted to `resume()`
- **THEN** the result is redacted `DENIED` with `INVALID_APPROVAL`, and no target invocation occurs

#### Scenario: Cross-tenant token cannot enter dispatch
- **WHEN** a token is presented under a different tenant or principal than its pending request
- **THEN** the result is redacted `DENIED`, no permit is issued, and the target invocation count is zero
