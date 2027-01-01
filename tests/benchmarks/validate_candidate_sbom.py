"""Fail-closed checks for candidate SPDX inventories and artifact identity."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from typing import Any

from tests.benchmarks.check_wheel import check, check_sdist
from tests.benchmarks.generate_source_sbom import apply_reviewed_licenses


def _digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def package_set_digest(document: dict[str, Any]) -> str:
    """Bind review to exact package claims, excluding Syft's run timestamp."""
    claims = [{key: package.get(key) for key in (
        "SPDXID", "name", "versionInfo", "licenseDeclared", "sourceInfo",
        "externalRefs", "checksums",
    )} for package in document["packages"]]
    claims.sort(key=lambda item: str(item["SPDXID"]))
    encoded = json.dumps(claims, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(encoded).hexdigest()


def validate_inventory(path: Path, schema_tool: Path | None = None) -> dict[str, Any]:
    """Check machine-verifiable SPDX structure without asserting human review."""
    if schema_tool is not None:
        subprocess.run([str(schema_tool), "--infile", str(path)], check=True,
                       capture_output=True, text=True)
    document: dict[str, Any] = json.loads(path.read_text())
    if document.get("spdxVersion") != "SPDX-2.3":
        raise ValueError(f"{path.name}: expected SPDX-2.3")
    packages = document.get("packages")
    relationships = document.get("relationships")
    if not isinstance(packages, list) or not packages:
        raise ValueError(f"{path.name}: packages are missing")
    if not isinstance(relationships, list) or not relationships:
        raise ValueError(f"{path.name}: relationships are missing")
    ids = {item.get("SPDXID") for item in packages if isinstance(item, dict)}
    if len(ids) != len(packages) or None in ids:
        raise ValueError(f"{path.name}: package identities are missing or repeated")
    for package in packages:
        if not package.get("name") or not package.get("versionInfo"):
            raise ValueError(f"{path.name}: unresolved package version or name: {package.get('SPDXID')}")
    return document


def validate_source(source: Path, review: Path, schema_tool: Path | None = None) -> None:
    document = validate_inventory(source, schema_tool)
    if not review.is_file():
        raise ValueError("complete source license review record is missing")
    # CI retains the unreviewed scanner output; apply the separately reviewed
    # declarations only while deciding whether this exact inventory may ship.
    apply_reviewed_licenses(document, review)
    record: dict[str, Any] = json.loads(review.read_text())
    if record.get("schema") != 1 or record.get("package_set_sha256") != package_set_digest(document):
        raise ValueError("license review is not bound to this source package set")
    if not record.get("reviewer") or not record.get("reviewed_at"):
        raise ValueError("license review attribution is missing")
    reviewed = record.get("packages")
    if not isinstance(reviewed, dict):
        raise TypeError("license review package records are missing")
    package_ids = {item["SPDXID"] for item in document["packages"]}
    if set(reviewed) != package_ids:
        raise ValueError("license review does not cover every source package")
    for package in document["packages"]:
        identifier = package["SPDXID"]
        declaration = package.get("licenseDeclared")
        entry = reviewed[identifier]
        if not declaration or declaration == "NOASSERTION":
            raise ValueError(f"unresolved source license: {identifier}")
        if not isinstance(entry, dict) or entry.get("name") != package["name"] or (
            entry.get("version") != package["versionInfo"] or entry.get("license") != declaration
        ):
            raise ValueError(f"license review mismatch: {identifier}")
        evidence = entry.get("evidence")
        if not isinstance(evidence, str) or not evidence.startswith("https://"):
            raise ValueError(f"license review evidence is missing: {identifier}")


def validate_shipped(artifact: Path, shipped: Path,
                     schema_tool: Path | None = None) -> None:
    if artifact.suffix == ".whl":
        check(artifact)
    elif artifact.name.endswith(".tar.gz"):
        check_sdist(artifact)
    else:
        raise ValueError("unsupported candidate artifact")
    document = validate_inventory(shipped, schema_tool)
    comment = document.get("documentComment", "")
    if f"Artifact-specific shipped view for {artifact.name}; sha256:{_digest(artifact)}." not in comment:
        raise ValueError("shipped view does not match candidate digest")
    if any("benchmark-only" in str(package.get("sourceInfo", "")) or
           package.get("name", "").lower() in {"dataoad", "mcphub"}
           for package in document["packages"]):
        raise ValueError("non-shipped benchmark package is claimed in candidate view")
    if any(package.get("licenseDeclared") in {None, "NOASSERTION"}
           for package in document["packages"]):
        raise ValueError("candidate view has an unresolved license")
    if not any(package["name"].lower().replace("-", "_") == "dispatchguard"
               for package in document["packages"]):
        raise ValueError("candidate package is absent from shipped view")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--review", type=Path)
    parser.add_argument("--inventory-only", action="store_true")
    parser.add_argument("--artifact", type=Path)
    parser.add_argument("--shipped", type=Path)
    parser.add_argument("--schema-tool", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.inventory_only:
            if args.review is not None or args.artifact is not None or args.shipped is not None:
                parser.error("--inventory-only cannot be combined with release review options")
            validate_inventory(args.source, args.schema_tool)
            return
        if args.review is None:
            parser.error("release validation requires --review")
        validate_source(args.source, args.review, args.schema_tool)
        if (args.artifact is None) != (args.shipped is None):
            parser.error("--artifact and --shipped must be provided together")
        if args.artifact is not None and args.shipped is not None:
            validate_shipped(args.artifact, args.shipped, args.schema_tool)
    except (TypeError, ValueError) as exc:
        parser.exit(1, f"candidate review blocked: {exc}\n")


if __name__ == "__main__":
    main()
