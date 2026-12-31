# Walking-skeleton delivery

## Purpose

Specify tested wheel claims and evidence-based validation gate reporting for the walking skeleton.

## Requirements

### Requirement: Claimed wheels are built and tested

CI SHALL build wheels for every platform claimed for the current slice and SHALL clean-install each wheel. On each claimed Linux x86_64, macOS arm64, and Windows x86_64 target, CI SHALL pass the complete Rust workspace test suite, the complete Python test suite (including FFI, conformance, security, and fault cases), and the feature-gated native panic-injection test. The fault-injection variant SHALL remain a test artifact and SHALL NOT be presented as a release wheel. Shared vector files SHALL be decoded as UTF-8 on every platform. The project SHALL NOT claim support for a current binary based only on configuration, a successful build, or incomplete tests.

#### Scenario: Wheel is claimed as supported
- **WHEN** a platform appears in the supported wheel matrix for the current binary
- **THEN** CI evidence shows a successful build, clean installation, full Rust and Python suites, and native panic-injection test on that platform

#### Scenario: Platform wheel fails validation
- **WHEN** a claimed platform fails build, installation, or any required test
- **THEN** that platform is not reported as supported for the current binary until the failure is resolved

#### Scenario: Unicode contract vectors on Windows
- **WHEN** Windows runs the shared contract-hash vectors from the clean-installed wheel checkout
- **THEN** it reads their UTF-8 text and produces the same accepted and rejected results as Linux and macOS

#### Scenario: Test-only panic variant
- **WHEN** CI builds the feature-gated panic-injection variant
- **THEN** it runs the containment test and excludes that variant from release artifacts and platform support claims

### Requirement: Validation gates are reported from evidence

The project SHALL report the applicable Gates C, D, and E using the PRD section 19 thresholds and SHALL NOT mark a gate passed merely because a feature or CI job exists. Retired Gates A and B SHALL NOT be reported as pending or passed current gates. The public readiness review SHALL distinguish proven current-binary test results, local-only performance and fuzz evidence, missing P0 controls, and unmet release criteria; it SHALL NOT describe the current build as production ready while those criteria remain open.

#### Scenario: Walking skeleton builds but Gate D evidence is incomplete
- **WHEN** wheels build but clean-install tests, FFI latency, event-loop stall, or panic-containment evidence is missing
- **THEN** Gate D is not marked `PASSED`

#### Scenario: Independent integrations or form preference are untested
- **WHEN** Gate C integrations or Gate E preference evidence are incomplete
- **THEN** the applicable gate remains unpassed and the missing evidence is recorded

#### Scenario: Retired gates appear in a historical record
- **WHEN** a historical document mentions Gate A interviews or Gate B comparisons
- **THEN** current status identifies them as retired rather than passed or pending

#### Scenario: Current binary has a red platform job
- **WHEN** a current-binary wheel job fails on a claimed platform
- **THEN** the readiness review reports that failure and does not reuse an older green matrix as proof for the current binary

#### Scenario: Local performance result is reported
- **WHEN** the readiness review cites a local p95 invocation measurement
- **THEN** it states the measured environment and does not infer sustained multi-tenant throughput or bounded memory from that measurement

#### Scenario: P0 controls remain incomplete
- **WHEN** the readiness review describes current adoption readiness
- **THEN** it identifies missing P0 controls and release criteria separately from implemented safeguards and makes no production-ready claim

### Requirement: Public readiness and security documentation tracks current evidence

The project SHALL publish a scoped threat model and SHALL update user-facing API, benchmark, adapter, validation, dependency, and readiness documentation when the implemented behavior or evidence changes. It SHALL distinguish tested current-binary behavior, local timing, provider-free framework checks, unsupported comparator controls, and outstanding release criteria. It SHALL NOT describe the project as production ready before PRD §17 and the applicable Gates C and E have evidence. The PRD SHALL remain frozen absent owner authorization, and `AGENTS.md` rules SHALL not change without an identified conflict and owner decision.

#### Scenario: Framework evidence is reported consistently
- **WHEN** the current wheel matrix has passed the guarded Pydantic suite
- **THEN** readiness and dependency documents no longer say framework wheel evidence is pending or absent

#### Scenario: Threat model covers the new host result surface
- **WHEN** the public result contract is documented
- **THEN** the threat model identifies trusted host context, untrusted tool inputs and outputs, redaction, journal and key boundaries, replay guard, benchmark fixtures, and residual risks

#### Scenario: Benchmark report does not complete release gates by itself
- **WHEN** a local benchmark matrix and threat model are published
- **THEN** readiness still records missing license, SBOM, trusted publishing, provider-specific integration, and independent Gate C/E evidence

#### Scenario: Public examples match implemented fields
- **WHEN** a host follows the README or API usage example
- **THEN** it can supply optional correlation context and interpret certainty, evidence, redacted error, and audit ID without mistaking an error for confirmed no-effect or an audit ID for delivery proof

#### Scenario: New wheel claim requires current evidence
- **WHEN** documentation claims a wheel platform for the updated binary
- **THEN** it links that binary's clean-install, full-suite, and panic-containment results rather than only an older green run
