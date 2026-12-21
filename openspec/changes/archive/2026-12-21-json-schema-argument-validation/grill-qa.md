# Locked decisions — JSON Schema argument validation

These owner answers govern the proposal, specs, design, and tasks for this change. The [PRD](../../../../docs/PRD.md) remains authoritative.

## 1. Change scope

**Question:** Should this change cover only FR-004 schema and argument validation, leaving policy decisions and approval tokens for the following change?

**Owner decision:** Yes. Complete FR-004 only. Establish the validated-argument boundary required before FR-005 policy and approval work.

## 2. Schema references

**Question:** Should v1 allow local `$ref` and embedded `$defs` but reject network and file references at registration?

**Owner decision:** Yes. Registered schemas must be self-contained. Do not fetch external schema resources during registration or invocation.

## 3. Dialect and schema validity

**Question:** How should contracts without `$schema` or with a different dialect be handled?

**Owner decision:** Interpret an omitted `$schema` as Draft 2020-12, validate schema documents against that draft during registration, and reject an explicit older or unknown dialect.

## 4. Validator implementation

**Question:** Should the core use a vetted Draft 2020-12 validator crate, compile/cache validators at registration, and disable network/file resolution?

**Owner decision:** Yes. Select a vetted offline Rust validator. Before adding it, verify the exact version against Rust 1.100, license policy, dependency audit, and conformance tests. Do not implement the standard in bespoke core code.

## 5. Resource bounds

**Question:** Should this slice bound schema and argument size and nesting, with measured, documented defaults and fail-closed errors?

**Owner decision:** Yes. Choose conservative defaults from measured workloads, document them, and reject oversized or overly nested schemas and arguments before policy or dispatch.

## 6. `format` behavior

**Question:** Should Draft 2020-12 `format` keep its default annotation semantics instead of becoming an assertion?

**Owner decision:** Yes. `format` remains an annotation; document that `format: "email"` or `"uri"` alone is not an authorization check. Use asserted keywords for required checks. This follows the [Draft 2020-12 format vocabulary](https://json-schema.org/draft/2020-12/release-notes).

## 7. Unknown keywords

**Question:** Should registration accept unknown extension keywords as annotations, or reject them to catch misspelled security rules?

**Owner decision:** Reject unknown schema keywords in the v1 safety profile. Recognized Draft 2020-12 keywords and standard annotation keywords remain allowed. This restriction must be documented as a profile choice.

## 8. Invalid argument result

**Question:** Should a schema mismatch return the PRD's terminal `REJECTED_INVALID` invocation state or preserve today's `InvalidInvocationError` exception?

**Owner decision:** Return an `InvocationResult` with `state=REJECTED_INVALID`, zero target invocations, and a redacted reason. Do not store raw arguments. This changes the current callable API for schema mismatches to match PRD §5.4.

## 9. Unified invalid invocation path

**Question:** Should unknown tool IDs and strict-JSON failures join the same `REJECTED_INVALID` result path, while programmer misuse remains a typed exception?

**Owner decision:** Yes. Unify invalid invocation outcomes in the core result path. Non-dict Python arguments and similar programmer misuse may remain typed exceptions.

## 10. Rejection persistence

**Question:** Should a pre-dispatch `REJECTED_INVALID` result carry a redacted in-memory audit event without adding a SQLite journal row in this slice?

**Owner decision:** Yes. Keep the dispatch journal unchanged. Defer durable delivery and retention for rejected-call audit events to FR-011. No raw arguments or sensitive schema values enter the event.

## 11. Regex safety

**Question:** Should the v1 profile reject regular-expression features that require backtracking and use a linear-time engine for `pattern` and `patternProperties`?

**Owner decision:** Yes. Support ordinary linear-time patterns, reject unsupported backtracking constructs at registration, and test adversarial validation time. This is a documented safety profile restriction.

## 12. Result disclosure

**Question:** Should invalid results expose a generic code or distinct failure details?

**Owner decision:** Expose one stable, redacted `INVALID_INVOCATION` reason code for schema mismatch, unknown tool, or malformed arguments. Do not include schema paths, rejected values, or sensitive contract content in model-visible text.

## 13. Trusted scope callback failure

**Question:** If a trusted `scope_key` callback raises or returns an invalid key after schema validation, should it become `REJECTED_INVALID` or remain a typed host error?

**Owner decision:** Keep a redacted typed host error. The arguments passed validation; the trusted callback failed. Do not dispatch the target or expose callback exception text.
