## ADDED Requirements

### Requirement: Claimed wheels are built and tested
CI SHALL build wheels for every platform claimed for the walking skeleton and SHALL clean-install each wheel and run an FFI-inclusive integration test. The project SHALL NOT claim support for a platform based only on configuration or an untested build.

#### Scenario: Wheel is claimed as supported
- **WHEN** a platform appears in the supported wheel matrix
- **THEN** CI evidence shows a successful build, clean installation, and FFI-inclusive integration test on that platform

#### Scenario: Platform wheel fails validation
- **WHEN** a claimed platform fails build, installation, or integration testing
- **THEN** that platform is not reported as supported until the failure is resolved

### Requirement: Validation gates are reported from evidence
The project SHALL report Gates A, B, and D using the PRD section 19 thresholds and SHALL NOT mark a gate passed merely because a walking-skeleton feature or CI job exists.

#### Scenario: Walking skeleton builds but Gate D evidence is incomplete
- **WHEN** wheels build but clean-install tests, FFI latency, event-loop stall, or panic-containment evidence is missing
- **THEN** Gate D is not marked `PASSED`

#### Scenario: Interviews or competitive experiments are incomplete
- **WHEN** Gate A interviews or Gate B hands-on comparisons lack the required evidence
- **THEN** the corresponding gate remains unpassed and the missing evidence is recorded
