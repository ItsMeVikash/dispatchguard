# Walking-skeleton validation record

Initial local evidence: 2026-12-17. CI evidence updated 2026-12-18. Gates A and B remain open; the walking-skeleton technical Gate D threshold is met.

| Gate | PRD section 19 threshold | Evidence and status |
| --- | --- | --- |
| A | 8–12 production-agent engineer interviews; at least 5 real incidents and at least 3 bespoke or inadequate mitigations | No completed interviews or incident evidence are recorded. Unpassed. |
| B | Hands-on six-requirement comparison; at least 3 requirements unmet by any single option without over one day of glue | No hands-on comparison results are recorded. Unpassed. |
| D | Clean-install and FFI integration for every claimed wheel; p95 below 2 ms with 1,000 tools; event-loop and panic evidence | Passed for the walking-skeleton matrix: all three [PR wheel jobs](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50228245387) built, clean-installed, and passed FFI tests; local p95, event-loop, and panic evidence follows. |

Local measurements used macOS arm64, Python 3.11, a debug `maturin develop` build, 1,000 registered tools, 200 completed calls, and a local SQLite journal. Run `python tests/benchmarks/local_gate_d.py` to reproduce. A full run measured FFI-inclusive `Runtime.invoke` p50 0.546 ms and p95 0.661 ms; native `begin`, including the durable `DISPATCHING` commit, p95 0.135 ms; and native final commit p95 0.072 ms. A prior run of the same invoke loop had p95 1.250 ms, so these observations show local variability. A 1 ms event-loop heartbeat alongside 100 invocations had excess delay p95 0.183 ms and maximum 0.220 ms. These are development-machine observations, not a release-build or cross-platform result. The script does not yet isolate validation, guard, and policy time from the journal commit, nor measure concurrency, memory, or fingerprint throughput.

`tests/ffi/test_event_loop.py` passes a deterministic event-loop responsiveness check while native `begin` is delayed on a worker. A feature-gated native build passes `tests/ffi/test_panic_injection.py`, verifying typed pre-dispatch panic containment and an unknown, replay-blocking post-dispatch recovery. The heartbeat measurement above is a local stall sample. A release macOS arm64 wheel also built locally, installed in a fresh Python 3.11 virtual environment, and passed a callable FFI smoke invocation. The [PR wheel workflow](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50228245387) passed build, clean install, and FFI testing on Linux x86_64 manylinux, macOS arm64, and Windows x86_64. These are the CI-tested wheel targets for this slice; wheel distribution has not been published.

The first slice omits contract hashes, approval tokens, MCP, framework integration, deadlines, and output limits. Gate D applies to this delivery slice and does not establish production readiness. The local and CI results cannot substitute for Gates A or B.
