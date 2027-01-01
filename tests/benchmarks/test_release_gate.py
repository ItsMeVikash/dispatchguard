"""A tag cannot select a candidate without exact protected-commit evidence."""

from __future__ import annotations

from typing import Any

import pytest

from tests.benchmarks.release_gate import (
    select_green_run,
    validate_flags,
    validate_signed_tag,
    validate_tag,
)


@pytest.mark.parametrize("tag,protected,version", [
    ("v0.1.0-rc1", "true", "0.1.0"),
    ("v0.1.1", "true", "0.1.0"),
    ("v01.1.0", "true", "1.1.0"),
    ("v0.1.0", "false", "0.1.0"),
])
def test_tag_gate_rejects_unstable_mismatched_or_unprotected(
    tag: str, protected: str, version: str,
) -> None:
    with pytest.raises(ValueError):
        validate_tag(tag, protected, version)


def test_tag_gate_accepts_exact_protected_stable_tag() -> None:
    validate_tag("v0.1.0", "true", "0.1.0")


def test_run_gate_requires_green_master_push_for_exact_commit() -> None:
    run: dict[str, Any] = {"headSha": "abc", "headBranch": "master", "event": "push",
                           "status": "completed", "conclusion": "success", "databaseId": 42}
    assert select_green_run([run], "abc", "wheels.yml") == 42
    for change in ({"headSha": "def"}, {"headBranch": "feature"},
                   {"event": "pull_request"}, {"status": "in_progress"},
                   {"conclusion": "failure"}):
        with pytest.raises(ValueError, match="no successful master run"):
            select_green_run([run | change], "abc", "wheels.yml")


def test_declared_flags_are_version_bound_and_both_required() -> None:
    flags: dict[str, Any] = {"schema": 1, "version": "0.1.0",
                             "gate_c_passed": True, "gate_e_passed": True}
    validate_flags(flags, "0.1.0")
    for change in ({"version": "0.1.1"}, {"gate_c_passed": False},
                   {"gate_e_passed": False}, {"gate_c_passed": "true"}):
        with pytest.raises(ValueError):
            validate_flags(flags | change, "0.1.0")


def test_signed_tag_must_be_annotated_verified_and_target_exact_commit() -> None:
    tag_ref: dict[str, Any] = {"ref": "refs/tags/v0.1.0",
                               "object": {"type": "tag", "sha": "tag-sha"}}
    tag_object: dict[str, Any] = {"sha": "tag-sha", "tag": "v0.1.0",
                                  "object": {"type": "commit", "sha": "commit-sha",
                                             "url": "https://api.github.com/example"},
                                  "verification": {"verified": True, "reason": "valid",
                                                   "signature": "signed", "payload": "payload"}}
    validate_signed_tag("v0.1.0", "commit-sha", "tag-sha", tag_ref, tag_object)
    bad_refs = [tag_ref | {"object": {"type": "commit", "sha": "commit-sha"}},
                tag_ref | {"ref": "refs/tags/v0.1.1"}]
    for bad_ref in bad_refs:
        with pytest.raises(ValueError):
            validate_signed_tag("v0.1.0", "commit-sha", "tag-sha", bad_ref, tag_object)
    bad_objects = [tag_object | {"sha": "other-tag"},
                   tag_object | {"object": {"type": "commit", "sha": "other-commit"}},
                   tag_object | {"verification": {"verified": False, "reason": "unsigned"}},
                   tag_object | {"verification": {"verified": True, "reason": "partially_verified",
                                                  "signature": "signed", "payload": "payload"}}]
    for bad_object in bad_objects:
        with pytest.raises(ValueError):
            validate_signed_tag("v0.1.0", "commit-sha", "tag-sha", tag_ref, bad_object)
