## MODIFIED Requirements

### Requirement: Execution states preserve certainty

The core SHALL enforce legal state transitions through one transition function. It SHALL move invalid invocations from `CREATED` to terminal `REJECTED_INVALID` before policy or dispatch, returning a redacted result with no dispatch journal row or permit. It SHALL report `UNKNOWN_AFTER_DISPATCH` with an explicit unknown flag whenever an effectful call may have reached the target but lacks a definitive outcome. It SHALL NOT report such a call as a confirmed failure.

#### Scenario: Response lost after callable begins
- **WHEN** an effectful callable may have acted and its definitive result is lost
- **THEN** the returned state is `UNKNOWN_AFTER_DISPATCH` with the unknown flag and `DENY_RETRY`

#### Scenario: Illegal state transition
- **WHEN** a caller requests a transition that is not in the legal transition table
- **THEN** the core returns a typed error and does not silently change the state

#### Scenario: Invalid request
- **WHEN** an unknown tool, invalid strict JSON, or schema-invalid arguments are submitted
- **THEN** the call returns `REJECTED_INVALID` before policy and dispatch, creates no dispatch journal row or permit, and the callable invocation count is zero

#### Scenario: Rejected request does not weaken later certainty
- **WHEN** an invalid invocation is followed by a separate authorized effectful invocation whose outcome becomes ambiguous
- **THEN** only the invalid invocation is `REJECTED_INVALID`; the later outcome remains `UNKNOWN_AFTER_DISPATCH` with replay blocked under the existing guard
