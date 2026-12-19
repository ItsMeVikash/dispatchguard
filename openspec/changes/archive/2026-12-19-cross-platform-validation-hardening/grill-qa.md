# Grill decisions — cross-platform validation hardening

The project owner answered these questions on 2026-12-19. Proposal, design, specs, and tasks for this change must follow these decisions. Product requirements remain in `docs/PRD.md`; this file does not revise them.

## Q1 — Which finding should the next change address?

**Question:** Should the new change repair the confirmed Windows wheel CI failure before expanding core policy and approval work, or combine it with that work?

**Owner decision:** Fix Windows CI and validation evidence first. Keep core policy and approval as a later change.

**Effect on artifacts:** Scope this change to cross-platform validation and readiness reporting. Do not implement policy, approval, or other P0 behavior here.

## Q2 — Should the readiness assessment be public?

**Question:** Should this change publish an evidence-based readiness review that distinguishes implemented controls, missing P0 controls, and release blockers?

**Owner decision:** Yes, publish a concise readiness review.

**Effect on artifacts:** Record current evidence and limitations without a production-ready claim. Distinguish a known CI failure from P0 features scheduled for later steps.

## Q3 — What does the three-platform CI gate cover?

**Question:** Should the matrix run the full Rust workspace tests, full Python tests including security and fault tests, and a feature-gated panic-injection wheel on Linux, macOS, and Windows, while leaving coverage-guided fuzzing, dependency audits, and benchmarks as separate activities?

**Owner decision:** Yes. Use that full three-platform test gate.

**Effect on artifacts:** Plan `cargo test --workspace` and full `pytest -q` against clean-installed wheels on each claimed target. Build and test the fault-injection variant on each target without presenting that test-only variant as a release artifact. Preserve separate fuzz, audit, and benchmark evidence.

## Evidence behind these decisions

- The [2026-12-18 push wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50316059393) passed Linux and macOS but failed during Windows Python test collection: `test_contract_hashes.py` decoded a UTF-8 vector file with cp1252 because `read_text()` omitted an encoding. The canonical JSON vector loader already specifies UTF-8.
- Local formatting, Clippy, Rust workspace tests, and full Python pytest passed during this review; Windows CI is the observed cross-platform blocker.
- The PRD and README already identify schema validation, approvals, deadlines, limits, MCP/framework adapters, release license, and independent integrations as future or missing work. This change records those facts and does not claim to complete them.
