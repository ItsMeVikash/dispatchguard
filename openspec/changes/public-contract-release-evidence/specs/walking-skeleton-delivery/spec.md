## ADDED Requirements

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
