## 1. Dependency and vectors

- [x] 1.1 Verify a current RFC 8785 Rust crate's version, license, Rust 1.100 compatibility, and transitive dependencies; document the choice against ADR-0007 and FR-012.
- [x] 1.2 Add fixed RFC 8785 and edge-case accept/reject vectors under `tests/conformance/vectors/` for the `canonical-json` scenarios.

## 2. Core and reference

- [x] 2.1 Add a strict-input Rust core canonicalization API with typed redacted errors and no changes to journal HMAC or FFI behavior.
- [x] 2.2 Add a test-only pure-Python reference under `reference/` that independently checks the shared vectors and remains outside wheel packaging.

## 3. Verification

- [x] 3.1 Add Rust unit/property and conformance tests for RFC output, invalid input, recursive ordering, and Rust/Python vector agreement.
- [x] 3.2 Add a canonicalization fuzz target and `tests/security/` canary/error regression tests; keep existing JSON fuzz and fault tests intact.
- [x] 3.3 Run OpenSpec validation, Rust formatting, Clippy, workspace tests, cargo deny/audit, maturin develop, full pytest, and fault/conformance pytest; record any unavailable tool or blocker accurately.
