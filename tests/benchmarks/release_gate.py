"""Validate a protected stable release tag against tested master evidence."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
STABLE_TAG = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\Z")
REQUIRED_WORKFLOWS = ("quality.yml", "wheels.yml", "fault-campaign.yml")


def validate_tag(tag: str, protected: str, package_version: str) -> None:
    match = STABLE_TAG.fullmatch(tag)
    if match is None or tag[1:] != package_version:
        raise ValueError("tag is not an exact stable package version")
    if protected != "true":
        raise ValueError("tag is not protected by a GitHub rule")


def select_green_run(runs: list[dict[str, Any]], sha: str, workflow: str) -> int:
    matching = [item for item in runs if item.get("headSha") == sha and
                item.get("headBranch") == "master" and item.get("event") == "push" and
                item.get("status") == "completed" and item.get("conclusion") == "success"]
    if not matching:
        raise ValueError(f"no successful master run for {workflow} at tagged commit")
    run_id = matching[0].get("databaseId")
    if not isinstance(run_id, int) or run_id <= 0:
        raise ValueError(f"invalid run identity for {workflow}")
    return run_id


def validate_flags(flags: dict[str, Any], version: str) -> None:
    if flags.get("schema") != 1 or flags.get("version") != version:
        raise ValueError("release flags do not match the tagged package version")
    if flags.get("gate_c_passed") is not True or flags.get("gate_e_passed") is not True:
        raise ValueError("Gate C and E have not been declared passed")


def validate_signed_tag(tag: str, sha: str, local_tag_sha: str,
                        tag_ref: dict[str, Any], tag_object: dict[str, Any]) -> None:
    ref_object = tag_ref.get("object", {})
    verification = tag_object.get("verification", {})
    if tag_ref.get("ref") != f"refs/tags/{tag}" or ref_object.get("type") != "tag":
        raise ValueError("release ref is not an annotated tag")
    if ref_object.get("sha") != local_tag_sha or tag_object.get("sha") != local_tag_sha:
        raise ValueError("signed tag object differs from the checked-out ref")
    target = tag_object.get("object", {})
    if tag_object.get("tag") != tag or target.get("type") != "commit" or target.get("sha") != sha:
        raise ValueError("signed tag does not target the tested commit")
    if verification.get("verified") is not True or verification.get("reason") != "valid" or (
        not verification.get("signature") or not verification.get("payload")
    ):
        raise ValueError("tag signature is not fully verified by GitHub")


def _run(*args: str) -> str:
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True,
                          text=True).stdout.strip()


def check_release(tag: str, protected: str, sha: str, repository: str) -> tuple[int, int]:
    version = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["version"]
    validate_tag(tag, protected, version)
    validate_flags(json.loads((ROOT / "release/evidence-flags.json").read_text()), version)
    if not (ROOT / "release/source-license-review.json").is_file():
        raise ValueError("complete reviewed source inventory is missing")
    if _run("git", "rev-parse", "HEAD") != sha:
        raise ValueError("tagged checkout differs from the requested commit")
    local_tag_sha = _run("git", "rev-parse", f"refs/tags/{tag}^{{tag}}")
    tag_ref = json.loads(_run("gh", "api", f"repos/{repository}/git/ref/tags/{tag}"))
    ref_sha = tag_ref.get("object", {}).get("sha")
    if not isinstance(ref_sha, str):
        raise TypeError("annotated tag object is missing")
    tag_object = json.loads(_run("gh", "api", f"repos/{repository}/git/tags/{ref_sha}"))
    validate_signed_tag(tag, sha, local_tag_sha, tag_ref, tag_object)
    _run("git", "fetch", "--no-tags", "origin", "master:refs/remotes/origin/master")
    _run("git", "merge-base", "--is-ancestor", sha, "origin/master")
    selected: dict[str, int] = {}
    for workflow in REQUIRED_WORKFLOWS:
        output = _run("gh", "run", "list", "--repo", repository, "--workflow", workflow,
                      "--branch", "master", "--commit", sha, "--event", "push",
                      "--limit", "100", "--json",
                      "databaseId,headSha,headBranch,event,status,conclusion")
        selected[workflow] = select_green_run(json.loads(output), sha, workflow)
    return selected["quality.yml"], selected["wheels.yml"]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--protected", required=True)
    parser.add_argument("--sha", required=True)
    parser.add_argument("--repository", required=True)
    args = parser.parse_args()
    quality_run, wheels_run = check_release(args.tag, args.protected, args.sha, args.repository)
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with Path(output).open("a") as stream:
            stream.write(f"quality_run_id={quality_run}\n")
            stream.write(f"wheels_run_id={wheels_run}\n")
    else:
        print(json.dumps({"quality_run_id": quality_run, "wheels_run_id": wheels_run}))


if __name__ == "__main__":
    main()
