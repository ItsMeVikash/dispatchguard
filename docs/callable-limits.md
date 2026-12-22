# Callable execution limits

The FR-002/008/009/010 implementation uses these per-runtime defaults. The [OpenSpec change](../openspec/changes/archive/2026-12-22-python-callable-execution-limits/proposal.md) records their scope and acceptance criteria. The [three-platform wheel CI run](https://github.com/ItsMeVikash/dispatchguard/actions/runs/51054892614) passed for commit `b6ec802`.

| Limit | Finite default | Scope |
| --- | ---: | --- |
| Execution deadline | 30 seconds | Per invocation, including preflight, waiting, target, and output normalization |
| Global active calls | 16 | Per `Runtime` instance |
| Per-tool active calls | 4 | Per tool in one `Runtime` instance |
| Callable waiting entries | 32 | Per `Runtime` instance |
| Native preflight workers | 4 | Per `Runtime` instance |
| Native preflight waiting entries | 16 | Per `Runtime` instance |
| Model-visible output | 256 KiB | Per invocation, measured as compact UTF-8 JSON |

The host may lower or raise runtime capacities within validated finite bounds. A contract's `max_execution_time_ms` and `max_output_bytes` can only lower the effective per-call limits. A caller's trusted absolute deadline can only shorten the runtime deadline. Queue and active-call limits do not coordinate across multiple runtimes or processes.

`Runtime` and `Runtime.open` accept `default_timeout_ms` (1–3,600,000), `global_active_limit` (1–1,024), `per_tool_active_limit` (1–global limit), `waiting_limit` (0–4,096), `preflight_workers` (1–32), `preflight_waiting` (0–1,024), and `default_output_bytes` (1–16,777,216). Invalid host configuration raises a redacted `InvalidContractError`. `HostContext.deadline` accepts a timezone-aware UTC-convertible `datetime`; the runtime converts it to one monotonic deadline at invocation entry. A resumed call uses its fresh context deadline. Approval wait consumes no execution budget.

`FAILED_PRE_DISPATCH` with `DEADLINE_EXCEEDED` or `OVERLOADED`, and `CANCELLED_PRE_DISPATCH`, have no dispatch row or target call. A callable still running at expiry yields `UNKNOWN_AFTER_DISPATCH`; caller cancellation after dispatch yields `CANCELLED_AFTER_DISPATCH`. Both carry `unknown=True`, and an ambiguous effectful outcome retains the unresolved-action guard. A target that itself ends in cancellation yields `UNKNOWN_AFTER_DISPATCH`. Slots remain counted until continuing target work exits. Admission is FIFO among eligible calls, allowing another tool to proceed if the oldest tool has filled its per-tool slots.

Only strict JSON output is exposed. After a definite callable success, an oversized or non-JSON value is withheld with `output_withheld=True` and `OUTPUT_TOO_LARGE` or `OUTPUT_NOT_JSON`; if normalization exceeds the deadline, `OUTPUT_NORMALIZATION_TIMEOUT` is used. The state remains `SUCCEEDED`. Arbitrary Python result objects that callers previously saw directly are no longer returned. Raw output stays in Python and is excluded from the Rust audit and journal.

## Local baseline

Run `python tests/benchmarks/callable_limits_baseline.py` against an installed wheel. On 2026-12-22, macOS arm64, Python 3.11.15, the pre-limit development binary produced:

| Compact JSON input | Encoded bytes | Encoding p50 / p95 | `tracemalloc` peak |
| ---: | ---: | ---: | ---: |
| 1 KiB | 1,035 | 0.018 / 0.026 ms | 5,545 bytes |
| 64 KiB | 65,547 | 0.314 / 0.336 ms | 198,902 bytes |
| 256 KiB | 262,155 | 0.911 / 1.058 ms | 788,726 bytes |
| 1 MiB | 1,048,587 | 2.829 / 3.056 ms | 3,148,022 bytes |

Each encoding row uses 30 iterations of a one-field string object. A 10 ms synchronous read-only callable under the former unbounded scheduler completed 1, 4, 16, and 64 simultaneous calls in 13.144, 15.142, 30.097, and 92.431 ms respectively. The corresponding `tracemalloc` peaks were 14,773, 52,719, 159,559, and 598,318 bytes. Those observations motivated a 16-active default and a smaller per-tool ceiling; they do not establish production capacity, total process memory, tail latency under sustained load, or suitability for every host.

The rerun against the local limited wheel observed 16 submitted calls complete in 64.342 ms (248.7 submitted calls/s), with 12 peak admission entries, 22 peak asyncio tasks, 245,634 bytes of `tracemalloc` peak, and 0.833 ms maximum heartbeat excess delay. At 160 submitted calls (10× the global active limit), 20 succeeded and 140 returned `FAILED_PRE_DISPATCH`; peak admission queue was 16, peak asyncio tasks including caller-created tasks was 302, `tracemalloc` peak was 1,243,432 bytes, and maximum heartbeat excess delay was 7.317 ms. Ten sequential batches of 16 completed all 160 calls in 623.358 ms (256.7 submitted calls/s). A separate 1,000-tool local script measured FFI-inclusive invocation p95 1.348 ms, native `begin` including the effectful journal write p95 0.242 ms, and final journal commit p95 0.087 ms. These local samples do not establish resident memory, release-wheel speed, or latency on other platforms. The runtime bounds its own queue and workers; it cannot bound the host's own task creation.

Output limits for in-process callables are post-hoc. A callable can allocate more memory before returning; oversized output is withheld from the caller, not truncated into a model-visible partial value. Local cancellation does not stop continuing callable work.
