"""Keep publishing identity isolated from ordinary candidate jobs."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, cast

import pytest

yaml = pytest.importorskip("yaml")

ROOT = Path(__file__).resolve().parents[2]


def _jobs(workflow: str) -> dict[str, Any]:
    return cast("dict[str, Any]", yaml.safe_load(
        (ROOT / ".github/workflows" / workflow).read_text())["jobs"])


def test_only_attestation_and_publish_jobs_have_oidc() -> None:
    workflows = {name: _jobs(name) for name in
                 ("quality.yml", "wheels.yml", "fault-campaign.yml", "release-pypi.yml")}
    for workflow, jobs in workflows.items():
        for name, job in jobs.items():
            has_oidc = job.get("permissions", {}).get("id-token") == "write"
            assert has_oidc == ((workflow, name) in {
                ("wheels.yml", "candidate-attestation"), ("release-pypi.yml", "publish")})
            if name != "publish":
                assert job.get("environment") != "pypi"


def test_publish_job_requires_evidence_and_review_environment() -> None:
    jobs = _jobs("release-pypi.yml")
    publish = jobs["publish"]
    assert publish["needs"] == "verify-candidate"
    assert publish["environment"] == "pypi"
    assert publish["if"] == "vars.PUBLISH_ENABLED == 'true'"
    assert sum("pypa/gh-action-pypi-publish@" in step.get("uses", "")
               for step in publish["steps"]) == 1
    for job_name, job in jobs.items():
        if job_name != "publish":
            assert all("pypa/gh-action-pypi-publish@" not in step.get("uses", "")
                       for step in job["steps"])
    flags = json.loads((ROOT / "release/evidence-flags.json").read_text())
    assert flags["gate_c_passed"] is False
    assert flags["gate_e_passed"] is False


def test_source_review_blocks_release_but_not_development_ci() -> None:
    quality = _jobs("quality.yml")
    source_steps = quality["source-inventory-check"]["steps"]
    source_commands = "\n".join(step.get("run", "") for step in source_steps)
    assert "generate_source_sbom" in source_commands
    assert "--inventory-only" in source_commands
    assert "--schema-tool" in source_commands
    assert "--review" not in source_commands
    release = _jobs("release-pypi.yml")
    gate_commands = "\n".join(step.get("run", "")
                              for step in release["release-evidence"]["steps"])
    verify_commands = "\n".join(step.get("run", "")
                                for step in release["verify-candidate"]["steps"])
    assert "release_gate" in gate_commands
    assert "validate_candidate_sbom" in verify_commands
    assert "--review release/source-license-review.json" in verify_commands
