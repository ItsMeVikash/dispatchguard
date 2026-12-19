# Trusted ToolContract and fingerprints verification

Verified locally on 2026-12-18 against the approved `trusted-tool-contract-hashes` proposal, design, ADR-0009, and two delta specs. This change covers FR-001 and FR-012. `openspec validate trusted-tool-contract-hashes --strict` passed; all four planning artifacts are complete and all 32 implementation tasks are checked.

| Dimension | Evidence |
| --- | --- |
| Completeness | Six requirements and 37 scenarios reviewed across the two delta specs; typed core contracts, Python registration, three hashes, shared vectors, security tests, and documentation are present. |
| Correctness | Core registration, strict JSON, hash isolation, defaults, and invalid input are covered by Rust unit, conformance, and security tests. Python FFI tests cover returned hashes, rejection, scope, panic containment, GIL release, and unchanged dispatch behavior. Fault tests cover journal failure and recovery. |
| Coherence | The three hash inputs follow ADR-0009 and use Rust JCS; the Python reference is test-only. Trusted policy remains separate from the contract. `DISPATCHING`, permits, and unknown outcomes remain core-owned. |

Local gates passed: Rust formatting, Clippy, workspace tests, `cargo deny`, `cargo audit`, `maturin develop` in a pip-backed Python 3.11 environment, full pytest (62 passed, one feature-gated skip), fault/conformance pytest (47 passed), Ruff, and strict mypy. A separate feature-gated wheel passed the panic-injection test. The contract-hash fuzz target completed a 20,000-run coverage-guided campaign without a crash; see [validation.md](validation.md) for the bounded campaign and environment details.

The [pre-fix wheel run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50316059393) passed Rust vectors and the Linux and macOS clean-install tests, but Windows failed during Python collection because `test_contract_hashes.py` read UTF-8 vectors under the default cp1252 encoding. The approved cross-platform validation change repaired that loader; the [revised full-suite wheel jobs](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50454030380) passed Linux, macOS, and Windows, including the separate feature-gated panic test. Full JSON Schema 2020-12 checks and argument validation belong to FR-004. Approval tokens and the broader policy interface belong to the next build step. No Gate C or E result is claimed.
