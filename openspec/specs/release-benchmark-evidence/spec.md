# Release Benchmark Evidence

## Purpose

Specify reproducible local performance and matched comparator evidence for the release assessment.

## Requirements

### Requirement: The local-path measurement separates safety checks from durable commits

The benchmark suite SHALL measure p50 and p95 of local validation, drift, guard, and policy work with 1,000 registered tools on documented reference hardware, including FFI crossing and excluding the durable journal commit. It SHALL separately report FFI crossing, JSON serialization, effectful synchronous-commit latency, concurrency throughput, peak memory, fingerprint throughput, and event-loop responsiveness. Test-only timing probes SHALL grant no dispatch authority and SHALL be absent from shipped wheels. Shared-runner timing SHALL NOT be a blocking correctness gate.

#### Scenario: Reproduce the PRD local ceiling measurement
- **WHEN** the benchmark command runs the documented 1,000-tool workload
- **THEN** raw stage samples and derived p50/p95 identify the read-only check path and exclude the durable commit

#### Scenario: Effectful commit is reported separately
- **WHEN** the same fixture completes an effectful call
- **THEN** the report shows synchronous journal cost separately from local validation, guard, drift, and policy time

#### Scenario: Event-loop and memory limits are observed
- **WHEN** bounded concurrent workloads run with an event-loop heartbeat
- **THEN** the report records throughput, peak memory, and heartbeat delay with workload and environment metadata

### Requirement: Comparator measurements use pinned matched workloads

The suite SHALL compare the test-only Python reference, direct official MCP SDK, Pydantic AI direct and guarded, DispatchGuard, Dataoad, and MCPHub using exact recorded versions or revisions. It SHALL use matched payloads and fake targets within separate local-callable, framework, and MCP lanes, record topology and protocol differences, and label unsupported capability cells rather than implying equivalent controls. The Python reference SHALL remain test-only and excluded from wheels.

#### Scenario: Callable comparison uses one effect fixture
- **WHEN** DispatchGuard, Dataoad, and the Python reference run the supported callable workload
- **THEN** the report records the same target behavior, arguments, and fault trigger for each path and labels unsupported controls

#### Scenario: Framework comparison includes adapter cost
- **WHEN** Pydantic AI runs the same tool with and without DispatchGuard
- **THEN** the report shows both paths with the same model fixture and target, without attributing network-bound tool time to the runtime

#### Scenario: MCP gateway hop is disclosed
- **WHEN** direct SDK, DispatchGuard SDK, and MCPHub paths call the same loopback MCP target
- **THEN** the report identifies the gateway hop, protocol differences, and each pinned SDK or gateway revision

#### Scenario: Reference baseline is not shipped
- **WHEN** a clean wheel is inspected
- **THEN** the test-only reference execution path, comparator packages, and timing probes are absent

### Requirement: Raw benchmark and safety evidence is reproducible and honest

The benchmark publication SHALL include scripts, raw samples, fixture definitions, hashes, environment and build metadata, method, warmup and sample counts, version pins, and derived results. CI SHALL run deterministic fault and invocation-counter assertions for replay, drift, unauthorized dispatch, and zero-target denial; it SHALL NOT treat noisy shared-runner latency as a correctness test. Missing access, incompatible protocols, or unsupported comparator behavior SHALL be reported as a limitation without invented results or a production-readiness claim.

#### Scenario: Another reviewer recalculates the report
- **WHEN** a reviewer runs the pinned command on the documented fixture
- **THEN** the raw data and manifest support recalculating p50, p95, throughput, memory, and fingerprint measurements

#### Scenario: Lost response tests duplicate dispatch
- **WHEN** the fake provider applies an effect and drops its response
- **THEN** each supported path reports its observed outcome and target invocation count, while DispatchGuard remains unknown and blocks a new matching effectful call

#### Scenario: Drift and unauthorized calls are compared
- **WHEN** a fixture changes a reviewed contract or a caller lacks authorization
- **THEN** the report records each supported path's observed decision and target count, with DispatchGuard's denied or guard-blocked target count zero

#### Scenario: Comparator cannot run equivalently
- **WHEN** a pinned comparator cannot express the fixture or its protocol is incompatible
- **THEN** the cell is marked unsupported or non-equivalent with a reason, not assigned a fabricated latency or safety result

#### Scenario: Timing and gate claims remain scoped
- **WHEN** local results are added to validation and readiness records
- **THEN** they identify hardware, build, sample scope, and remaining release blockers without treating Gates C or E as passed
