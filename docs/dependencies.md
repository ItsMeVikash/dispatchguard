# Walking-skeleton dependency and version policy

The workspace is pinned to Rust 1.100 as the initial toolchain floor. Dependency metadata in the initial lockfile reports declared Rust requirements no higher than 1.89; CI must still verify the floor across the claimed platforms. The release profile retains `panic = "unwind"` for FFI panic containment. `Cargo.lock` is tracked for reproducible development and CI.

| Direct crate | Purpose | License reported by crates.io metadata |
| --- | --- | --- |
| `rusqlite` | Local durable SQLite journal, using bundled SQLite | MIT |
| `serde_json` | Strict JSON input boundary | MIT OR Apache-2.0 |
| `serde` with `derive` | Typed contract field admission after strict JSON parsing | MIT OR Apache-2.0 |
| `serde_json_canonicalizer` | RFC 8785 bytes after strict admission; `ryu-js` is its only new transitive dependency | MIT (`ryu-js`: Apache-2.0 OR BSL-1.0, resolved under Apache-2.0) |
| `thiserror` | Typed core errors | MIT OR Apache-2.0 |
| `hmac`, `sha2` | Keyed argument/guard correlation and SHA-256 contract fingerprints | MIT OR Apache-2.0 |
| `zeroize` | Clearing key material in Rust memory | Apache-2.0 OR MIT |
| `base64` | Strict, unpadded base64url approval token wire format; only `std` enabled | MIT OR Apache-2.0 |
| `getrandom` | Cryptographic approval nonce generation | MIT OR Apache-2.0 |
| `chacha20poly1305` | XChaCha20-Poly1305 encryption for the durable redacted audit spool | Apache-2.0 OR MIT |
| `uuid` | Invocation identifiers and strict host audit-acknowledgment ID parsing in the binding | Apache-2.0 OR MIT |
| `pyo3` | Thin native Python binding with `abi3-py311` | MIT OR Apache-2.0 |
| `proptest` (test only) | Input and state property tests | MIT OR Apache-2.0 |
| `tempfile` (test only) | Isolated SQLite journal tests | MIT OR Apache-2.0 |

Versions were checked with `cargo search` and `cargo info` on 2026-12-17 and resolved into `Cargo.lock` by `cargo check`. `cargo deny check && cargo audit` passed locally on 2026-12-17. The [deny policy](../deny.toml) permits Apache-2.0-compatible dependency licenses; unpublished local crates are excluded because the project owner has not selected a release license. No dependency is permitted to weaken the PRD's security invariants.

For FR-012's canonicalization slice, `serde_json_canonicalizer` 0.4.1 was selected on 2026-12-18 using `cargo info` and `cargo add`. Its only new transitive dependency is `ryu-js` 1.0.4 (declared Rust floor 1.71); the selected crates build under the workspace Rust 1.100 floor. The core owns strict JSON admission and exposes its own redacted API. The independent pure-Python `rfc8785` 0.1.4 package (Apache-2.0) is used by `reference/` for tests only and is not a runtime dependency or part of wheels. Shared fixed vectors check both implementations against RFC 8785 output.

For FR-005, cached `cargo info --offline` metadata selected `base64` 0.23.1 (Rust floor 1.71) and `getrandom` 0.4.4 (Rust floor 1.85). The sandbox could not resolve crates.io for a live `cargo search`; these exact releases resolved from the local registry and build under Rust 1.100. The binding declares `serde_json` directly for trusted callback data conversion; it was already present in the lockfile. The test-only Python approval reference uses the standard library plus the existing RFC 8785 helper. License/advisory check results for this change are recorded in [validation.md](validation.md).

Python 3.11 is the package minimum established by [ADR-0007](adr/0007-python-and-rust-version-policy.md) from the official MCP SDK metadata. The first claimed wheel targets are in [ADR-0008](adr/0008-first-wheel-matrix.md); a platform is supported only after CI build, clean-install, and FFI integration evidence.

The build backend is maturin 1.16 or newer within major version 1; 1.16.0 was the current PyPI release checked on 2026-12-17. The initial wheel targets are Linux x86_64 manylinux, macOS arm64, and Windows x86_64; their CI build, clean-install, and FFI results are recorded in [validation.md](validation.md).

For the MCP adapter, the optional `mcp>=2.0.0,<2.5` dependency is bounded to the official Python SDK v2 releases checked on 2026-12-23. Release 2.0.0 requires Python >=3.10; release 2.4.0 requires Python >=3.11, matching this package's Python 3.11 floor. Both report MIT licensing. Isolated Python 3.11 resolution and the eight public-transport probes in `tests/conformance/test_mcp_sdk_probe.py` passed with both exact releases. The probes cover request gating, same-origin and cross-origin redirect rejection, explicit proxy selection with environment proxy disabled, a streamed wire cap, observable pre-/post-response-byte transport failures, and `server/discover` negotiation with legacy `initialize` fallback. The adapter will expose a trusted strict mode that denies legacy fallback; the SDK's default `auto` mode permits it. These probes establish a usable SDK hook, not the finished adapter's correctness. The two resolved dependency sets report permissive MIT, BSD, Apache-2.0, MIT-0, and PSF licenses; no copyleft dependency was observed. The upper bound excludes untested SDK minor releases until their transport behavior is checked.

For audit encryption, `chacha20poly1305` 0.11.0 was selected after checking its published Rust 1.85 floor, Apache-2.0 OR MIT license, and XChaCha20-Poly1305 support. Its six newly locked crates compile with the current Rust 1.100.1 toolchain, and `cargo deny --offline check licenses` passes. The core uses it for the encrypted audit spool. The binding also declares the already locked `uuid` crate to reject malformed host audit acknowledgment IDs before any SQLite call.
