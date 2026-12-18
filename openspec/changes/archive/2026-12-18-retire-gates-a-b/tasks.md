## 1. Source policy

- [x] 1.1 Revise PRD §1.3, §14.2, §17–19 and its status/history notes to retire Gates A/B while retaining FR-007, FR-015, and Gates C/D/E.
- [x] 1.2 Update AGENTS.md's build-order note to match the revised PRD without changing engineering invariants.

## 2. Current reporting

- [x] 2.1 Update README.md and openspec/project.md to remove current A/B pending claims and preserve the still-open framework hook decision.
- [x] 2.2 Update docs/validation.md and docs/verification.md to distinguish retired A/B from the historical record and report C/D/E from evidence.
- [x] 2.3 Sync the modified walking-skeleton-delivery requirement to the current main spec, preserving its tested wheel requirement.

## 3. Verification

- [x] 3.1 Check all current A/B references and OpenSpec validation; run cargo fmt, Clippy, workspace tests, cargo deny/audit, maturin develop, full pytest, and fault/conformance pytest as required by AGENTS.md.
