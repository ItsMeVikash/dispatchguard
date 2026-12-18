## MODIFIED Requirements

### Requirement: Validation gates are reported from evidence
The project SHALL report the applicable Gates C, D, and E using the PRD section 19 thresholds and SHALL NOT mark a gate passed merely because a feature or CI job exists. Retired Gates A and B SHALL NOT be reported as pending or passed current gates.

#### Scenario: Walking skeleton builds but Gate D evidence is incomplete
- **WHEN** wheels build but clean-install tests, FFI latency, event-loop stall, or panic-containment evidence is missing
- **THEN** Gate D is not marked `PASSED`

#### Scenario: Independent integrations or form preference are untested
- **WHEN** Gate C integrations or Gate E preference evidence are incomplete
- **THEN** the applicable gate remains unpassed and the missing evidence is recorded

#### Scenario: Retired gates appear in a historical record
- **WHEN** a historical document mentions Gate A interviews or Gate B comparisons
- **THEN** current status identifies them as retired rather than passed or pending
