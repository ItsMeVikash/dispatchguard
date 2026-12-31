# Public contract and benchmark evidence: system context

This view accompanies [ADR-0020](../adr/0020-public-invocation-result-and-context-contract.md) and the [archived OpenSpec design](../../openspec/changes/archive/2026-12-30-public-contract-release-evidence/design.md). It describes the implemented host API and test-only evidence path; it does not claim release readiness.

```mermaid
C4Context
  title DispatchGuard public contract and release evidence - context

  Person(host, "Host developer", "Supplies trusted context and handles results")
  System(dispatchguard, "DispatchGuard", "Embeddable tool execution safety library")
  System_Ext(target, "Tool target", "Host callable or reviewed MCP server")
  System(benchmarks, "Benchmark harness", "Test-only matched workloads and fault fixtures")
  System_Ext(comparators, "Comparators", "Direct SDK, Pydantic AI, Dataoad and MCPHub")

  Rel(host, dispatchguard, "Invokes with trusted context and reads typed result", "Python API")
  Rel(dispatchguard, target, "Dispatches after durable permit", "Python or HTTPS")
  Rel(benchmarks, dispatchguard, "Measures guarded paths", "Local test API")
  Rel(benchmarks, comparators, "Runs matched supported fixtures", "Local benchmark")
  Rel(benchmarks, target, "Uses the same fake target where topology permits", "Loopback or Python")
```

The host remains responsible for identity and approval authentication. Comparator results are scoped to their pinned versions, supported capabilities, and disclosed topologies.
