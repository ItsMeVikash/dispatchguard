# Python callable execution limits

## Purpose

Specify callable execution, deadline, admission, cancellation, and output-limit behavior.

## Requirements

### Requirement: Python callable evidence reflects actual execution

The callable adapter SHALL execute synchronous targets in bounded workers and SHALL await any awaitable returned by a target, including coroutine functions and async callable objects. It SHALL NOT report `SUCCEEDED` for an unawaited coroutine. Registration SHALL reject identifiable async-generator targets; an unexpected async-generator return after dispatch SHALL not be iterated and SHALL map to `UNKNOWN_AFTER_DISPATCH` with its unknown flag. Ordinary target exceptions SHALL map to `FAILED_REPORTED`; target-side cancellation without caller cancellation SHALL map to `UNKNOWN_AFTER_DISPATCH` with its unknown flag.

#### Scenario: Synchronous callable completes
- **WHEN** an authorized synchronous callable returns a JSON-compatible value
- **THEN** the result is `SUCCEEDED` with that value and one target invocation

#### Scenario: Async callable completes
- **WHEN** an authorized async callable finishes and returns a JSON-compatible value
- **THEN** its awaitable is executed and the result is `SUCCEEDED` with one target invocation

#### Scenario: Async callable object completes
- **WHEN** a callable object's invocation returns an awaitable
- **THEN** the runtime awaits it before reporting a definitive outcome

#### Scenario: Target exception is reported evidence
- **WHEN** an authorized callable raises an ordinary exception after dispatch
- **THEN** the result is `FAILED_REPORTED` without exposing exception text in runtime-owned audit, journal, logs, or errors

#### Scenario: Target-side cancellation is uncertain
- **WHEN** an async target ends by raising `CancelledError` without caller cancellation
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with `unknown=true`, and an effectful tool remains guarded against replay

#### Scenario: Unsupported streaming result is not a false success
- **WHEN** a callable returns an async generator or streaming result
- **THEN** the runtime does not iterate or expose it and reports `UNKNOWN_AFTER_DISPATCH` with `unknown=true` and effectful replay protection

#### Scenario: Known async generator is refused at registration
- **WHEN** a host registers an identifiable async-generator target
- **THEN** registration fails with a typed redacted error and no target invocation occurs

### Requirement: One absolute deadline covers the callable lifecycle

Every invocation SHALL have an effective absolute deadline derived from a trusted timezone-aware UTC `HostContext.deadline` or a finite runtime default. A registered `max_execution_time_ms` SHALL only shorten that budget. Python SHALL convert the budget to a monotonic deadline at invocation entry and apply it through preflight, admission, target execution, and output normalization. Approval wait SHALL be excluded; `resume()` SHALL use a fresh trusted context and deadline. The core SHALL check remaining time before committing `DISPATCHING`.

#### Scenario: Existing caller receives a finite budget
- **WHEN** the host invokes a tool without an explicit deadline
- **THEN** the runtime applies its configured finite default and the contract cap if present

#### Scenario: Expiry before durable dispatch
- **WHEN** the effective deadline expires before `DISPATCHING` is committed
- **THEN** the result is `FAILED_PRE_DISPATCH` with a redacted deadline reason, no permit or dispatch row, and zero target invocations

#### Scenario: Expiry while callable outcome is unresolved
- **WHEN** the deadline expires after durable dispatch while the callable may still act
- **THEN** the result is `UNKNOWN_AFTER_DISPATCH` with `unknown=true`, and an effectful tool receives `DENY_RETRY` and an unresolved-action block

#### Scenario: Approval wait does not consume execution budget
- **WHEN** a call waits for approval and the host later resumes it with a valid token and a fresh context
- **THEN** the resumed execution uses a new deadline and only then waits for an admission slot

#### Scenario: Expiry during native commit is owned
- **WHEN** the caller's deadline expires while the final native check or journal commit is running
- **THEN** the runtime observes the native outcome, does not start the target after expiry, and conservatively finalizes any committed `DISPATCHING` state

### Requirement: Caller cancellation preserves dispatch certainty

The public async API SHALL return a typed cancellation result after required cleanup. Before durable `DISPATCHING`, cancellation SHALL return `CANCELLED_PRE_DISPATCH` without a permit, dispatch row, or target call. After durable `DISPATCHING`, cancellation while execution remains unresolved SHALL return `CANCELLED_AFTER_DISPATCH` with `unknown=true`; effectful replay SHALL remain guarded. Repeated caller cancellation SHALL NOT abandon native finalization or a possible permit.

#### Scenario: Queued call is cancelled
- **WHEN** the host cancels a call waiting for admission
- **THEN** the result is `CANCELLED_PRE_DISPATCH`, the queue entry is removed, and the target invocation count is zero

#### Scenario: Running callable is cancelled by host
- **WHEN** the host cancels a call after durable dispatch while its target may still run
- **THEN** the result is `CANCELLED_AFTER_DISPATCH` with `unknown=true`, and an effectful same-scope call is denied until authorized resolution

#### Scenario: Repeated cancellation does not lose finalization
- **WHEN** cancellation is requested again while a committed invocation is being finalized
- **THEN** the returned result preserves its unknown flag and the core completes the required journal and guard work

#### Scenario: Unclassified effect remains guarded
- **WHEN** a tool with effect `UNKNOWN` is cancelled after dispatch
- **THEN** it is treated as effectful and a matching invocation is blocked until `resolve()`

### Requirement: Callable work and waiting are bounded per runtime

One `Runtime` SHALL enforce trusted, finite global and per-tool active-call limits and bounded waiting capacity across concurrent event loops and Python threads. Python SHALL manage a work-conserving FIFO queue of eligible calls and remove cancelled or expired entries. Rust SHALL count and verify an opaque invocation-bound admission lease before final dispatch. A sync worker or async task that continues after its caller receives a timeout or cancellation result SHALL retain its active slot until it actually exits; late values SHALL not change the finalized result. Limits SHALL not be claimed across runtime instances or processes.
Native preflight submissions SHALL also have separate bounded active and waiting capacity; saturation SHALL return a redacted pre-dispatch overload result before policy and SHALL NOT create unbounded background work.

#### Scenario: Queue is full
- **WHEN** eligible calls exceed the configured active and waiting capacities
- **THEN** an excess call receives core-issued `FAILED_PRE_DISPATCH` with `OVERLOADED`, no permit or dispatch row, and zero target invocations

#### Scenario: Preflight capacity is full
- **WHEN** preflight workers and their bounded waiting entries are full
- **THEN** an excess call receives redacted `FAILED_PRE_DISPATCH` with `OVERLOADED`, no target call or dispatch row, and no queued background policy work

#### Scenario: One full tool does not block another eligible tool
- **WHEN** the oldest waiting call's tool has no free slot but another waiting call's tool has one
- **THEN** the eligible call may proceed without exceeding the global or per-tool limits

#### Scenario: Timed-out synchronous worker retains capacity
- **WHEN** a synchronous callable keeps running after its caller times out
- **THEN** its slot stays counted until it exits, and excess calls receive overload instead of starting more work

#### Scenario: Cancellation-suppressing async task retains capacity
- **WHEN** an async callable catches cancellation and continues after the caller receives a result
- **THEN** its slot stays counted until it exits and any late value is discarded

#### Scenario: Concurrent loops share one limit
- **WHEN** callers in multiple event loops and Python threads invoke tools on one `Runtime`
- **THEN** their combined active calls and waiting entries remain within that runtime's configured bounds

### Requirement: Oversized or unusable callable output is withheld without changing certainty

The callable adapter SHALL measure returned output as compact UTF-8 strict JSON after the callable completes, using the lower of a finite runtime cap and any registered `max_output_bytes`. It SHALL NOT call custom `repr()` or coerce arbitrary Python objects to strings. A confirmed success SHALL remain `SUCCEEDED` if encoding exceeds the byte cap, the value is not JSON-serializable, or output normalization exceeds the remaining deadline; `value` SHALL be withheld with `output_withheld=true` and a stable redacted reason. Only metadata SHALL cross to Rust for core-built result and audit construction; no raw output SHALL enter journal or audit records. The limit is post-hoc and SHALL NOT be described as preventing callable allocation.

#### Scenario: Output is within the cap
- **WHEN** a successful callable returns JSON output within the effective byte limit
- **THEN** the result is `SUCCEEDED` with the value and `output_withheld=false`

#### Scenario: Output exceeds the cap
- **WHEN** an effectful callable completes successfully with JSON output above the cap
- **THEN** the result remains `SUCCEEDED`, the value is withheld with `OUTPUT_TOO_LARGE`, and the tool is not retried as a failure

#### Scenario: Python object cannot be encoded
- **WHEN** a callable completes successfully with a non-JSON-serializable object
- **THEN** the result remains `SUCCEEDED` with `OUTPUT_NOT_JSON` and no object representation in runtime-owned audit, journal, logs, or errors

#### Scenario: Normalization runs out of time after a known success
- **WHEN** a callable definitively succeeds before the deadline but output normalization exceeds the remaining time
- **THEN** the result remains `SUCCEEDED` with `OUTPUT_NORMALIZATION_TIMEOUT` and its value withheld

#### Scenario: Secret in withheld output stays out of records
- **WHEN** a withheld callable value contains a canary secret
- **THEN** no canary appears in audit events, journal rows, logs, or returned error text
