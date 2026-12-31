# Benchmark evidence (in progress)

The provider-free framework lane has a separate [raw record](framework-macos-m2-2026-12-30.raw.json) and [derived summary](framework-macos-m2-2026-12-30.summary.json), using 10 warmups and 100 samples each for direct and guarded Pydantic AI `FunctionModel` calls on the same local target behavior. These runs include framework scheduling and the guarded path's local SQLite work; they are not provider latency or a §15.3 local-check measurement.

The approved [OpenSpec change](../../openspec/changes/archive/2026-12-30-public-contract-release-evidence/proposal.md) calls for a PRD §15.3–15.4 comparison. The [comparator manifest](../../tests/benchmarks/comparators.json) pins test-only source and package versions. The [callable raw record](callable-macos-m2-2026-12-30.raw.json) and [derived summary](callable-macos-m2-2026-12-30.summary.json) include a deliberately limited [Python reference](../../reference/execution_baseline.py). The source tree was dirty at measurement time, so the extension SHA-256 and fixture hashes identify the tested bits more precisely than the source revision. All selected latency lanes now have local samples, while feature parity, comparator throughput and memory, external-provider behavior, and release evidence remain incomplete. Do not interpret this page as a production-readiness claim.

The intended matched lanes are local callable (DispatchGuard, test-only reference, Dataoad), provider-free framework (direct Pydantic AI and guarded Pydantic AI), and loopback MCP (direct official SDK, DispatchGuard using that SDK, and MCPHub as an additional gateway hop). A missing or incompatible capability must be marked unsupported with its reason. The gateway hop and protocol/authentication differences must be recorded, not attributed to implementation language.

The final report must contain machine-readable raw samples, fixture hashes, exact pins, hardware/OS/Python/Rust/build and SQLite settings, warmup and sample counts, topology, p50 and p95 derivation, local read-only check path with 1,000 registered tools excluding commit, JSON serialization, FFI crossing, effectful synchronous commit, throughput, peak memory, fingerprint throughput, and event-loop heartbeat. Deterministic fault tests belong in CI; shared-runner timing is not a correctness gate. No metric is reported for an unrun lane.

## Raw record and ceiling calculation

Each current `*.raw.json` has `schema: 1`, a `kind`, an `environment` object, the pinned `manifest`, `warmup`, `samples_per_lane`, a `fixture` description, and `rows`. Each row identifies a `lane`, zero-based measured `index`, integer `elapsed_ns`, `target_calls`, `effects`, and the observed state. Warmup calls are excluded from `rows`. The companion `*.summary.json` is generated from the raw record; nearest-rank p95 is the sorted sample at index `ceil(0.95 × N) - 1`, and nearest-rank p50 uses `ceil(0.50 × N) - 1`. The fault record uses named `cells` because its observations are categorical, with `unsupported` and a reason where a comparator lacks a safety control.

PRD §15.3's ceiling applies to **one combined local check path**: validation, final drift decision, unresolved-action guard, and policy evaluation with 1,000 registered tools, including the Python-to-Rust FFI crossing and excluding the durable dispatch journal commit. Convert each measured nanosecond sample to milliseconds, compute nearest-rank p95 from the combined samples, and compare that value with **2 ms** (`p95 < 2.000 ms` passes). Report the commit distribution separately. The existing end-to-end callable and framework records include more work and cannot be used for this calculation.

The [local-path raw record](local-path-macos-m2-2026-12-30.raw.json) contains 100 measured checks after 10 warmups, with 998 callable registrations, one effectful callable, and one reviewed MCP registration. The read-only probe uses the core's validation, observed/reviewed MCP pin, unresolved-action lookup, and policy checks. It issues no permit. The atomic recheck during the durable dispatch commit remains authoritative and is included only in the separate commit samples. The Python-to-Rust call around the combined probe had p95 **0.074417 ms**; the isolated core check p95 was **0.067333 ms**, both on the reference Mac. The observed FFI-inclusive local check therefore falls below the 2 ms ceiling on this machine. This is a local measurement, not a cross-platform result or a claim about network calls.

The same record separately reports JSON serialization, an identity-only FFI crossing, Rust contract fingerprinting, effectful begin and final commits, 1,000 bounded-concurrency calls, peak Python traced memory and process RSS, and 100 event-loop heartbeat samples. The 1,000-call run used batches of four against configured eight-call admission and recorded about **679 calls/s**, **184,715** peak Python traced bytes, and **54,951,936** peak process RSS bytes. Those are workload-specific observations, not memory bounds or sustained-load guarantees. To reproduce with a non-shipped feature wheel:

```sh
.venv/bin/maturin build --release --offline --features benchmark-probe
.venv/bin/pip3 install --force-reinstall --no-deps target/wheels/dispatchguard-0.1.0-cp311-abi3-macosx_11_0_arm64.whl
PYTHONPATH=. .venv/bin/python -m tests.benchmarks.run_local_path \
  --warmup 10 --samples 100 --concurrent 1000 --output local-path.raw.json
```

Use the wheel filename emitted by maturin on the current platform. Rebuild and reinstall a normal wheel before packaging or ordinary validation; `benchmark-probe` must be absent from shipped wheels.

The [MCP raw record](mcp-macos-m2-2026-12-30.raw.json) and [derived summary](mcp-macos-m2-2026-12-30.summary.json) contain 100 measured calls per route after 10 warmups. The p95 values on the reference Mac were **1.131750 ms** for direct official SDK, **4.405250 ms** for DispatchGuard using that SDK, and **2.736042 ms** for the official SDK through MCPHub. The gateway is a separate loopback process and adds a hop; its authentication is disabled only for this fake fixture. These end-to-end loopback latencies include different safety work and topologies, so they are not an implementation-language ranking or a network-service prediction. Reproduce with `PYTHONPATH=. .venv/bin/python -m tests.benchmarks.run_mcp --mcphub-checkout /path/to/mcphub-at-pinned-revision --warmup 10 --samples 100 --output mcp.raw.json`, then run `PYTHONPATH=. .venv/bin/python -m tests.benchmarks.report mcp.raw.json --output mcp.summary.json`. The checkout needs its exact pinned pnpm install and backend build first.

The preliminary callable record was taken on a MacBook Pro `Mac14,7`, Apple M2, 16 GB RAM, macOS 27.3 arm64, Python 3.11.15 and Rust 1.100.1. It uses a release wheel, separate local SQLite files for durable lanes, 10 warmup calls and 100 measured calls per lane. Reproduce that lane with:

```sh
PYTHONPATH=. python -m tests.benchmarks.run_callable \
  --datoad-checkout /path/to/datoad-at-pinned-revision \
  --warmup 10 --samples 100 --output callable.raw.json
PYTHONPATH=. python -m tests.benchmarks.report callable.raw.json \
  --output callable.summary.json
```

The report uses nearest-rank p50 and p95. The Python reference has no durable receipt or replay guard, so its roughly microsecond path is a feature-limited baseline. Dataoad and DispatchGuard both use durable local SQLite work in this lane but differ in their safety contracts and scheduling. The samples do not isolate the PRD local check ceiling, and none represent a network tool call.

The [callable fault cells](callable-macos-m2-2026-12-30.faults.json) use an effect that increments before raising `TimeoutError`. The test-only reference and Dataoad label the observation `UNKNOWN`. A read-only Dataoad verifier then reconciled its receipt to `CONFIRMED` from the fixture counter and durable provider reference, without a second target call. DispatchGuard's callable adapter receives a reported Python exception, so it returns `FAILED_REPORTED` with `effect_uncertain=true`, `REPORTED_FAILURE` certainty, and a guard that denies the reworded follow-up. Each target ran once. This is a difference in evidence mapping, not proof that the reported failure had no effect. Authorization and drift cells unsupported by a comparator are labeled explicitly.
