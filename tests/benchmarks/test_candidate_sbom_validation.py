"""Release candidate evidence must match exact reviewed inventories and files."""

from __future__ import annotations

import hashlib
import json
import tarfile
from pathlib import Path
from typing import Any
from zipfile import ZipFile

import pytest

from tests.benchmarks.validate_candidate_sbom import (
    package_set_digest,
    validate_inventory,
    validate_shipped,
    validate_source,
)


def _write(path: Path, value: dict[str, Any]) -> None:
    path.write_text(json.dumps(value, sort_keys=True))


def _package(name: str = "dispatchguard", license_name: str = "Apache-2.0",
             version: str = "0.1.0", source_info: str = "") -> dict[str, Any]:
    return {"SPDXID": "SPDXRef-Package-1", "name": name,
            "versionInfo": version, "licenseDeclared": license_name,
            "sourceInfo": source_info}


def _document(package: dict[str, Any]) -> dict[str, Any]:
    return {"spdxVersion": "SPDX-2.3", "packages": [package],
            "relationships": [{"spdxElementId": "SPDXRef-DOCUMENT",
                               "relationshipType": "DESCRIBES",
                               "relatedSpdxElement": "SPDXRef-Package-1"}]}


def _review(source: Path, package: dict[str, Any]) -> dict[str, Any]:
    return {"schema": 1,
            "package_set_sha256": package_set_digest(json.loads(source.read_text())),
            "reviewer": "fixture reviewer", "reviewed_at": "2026-12-31",
            "packages": {"SPDXRef-Package-1": {
                "name": package["name"], "version": package["versionInfo"],
                "license": package["licenseDeclared"],
                "evidence": "https://example.org/reviewed-license"}}}


def _wheel(path: Path) -> None:
    with ZipFile(path, "w") as archive:
        archive.writestr("dispatchguard-0.1.0.dist-info/METADATA",
                         "Name: dispatchguard\nLicense-Expression: Apache-2.0\nLicense-File: LICENSE\n")
        archive.writestr("dispatchguard-0.1.0.dist-info/licenses/LICENSE",
                         Path("LICENSE").read_bytes())


def test_source_review_covers_exact_inventory(tmp_path: Path) -> None:
    package = _package()
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    _write(source, _document(package))
    _write(review, _review(source, package))
    validate_source(source, review)
    timestamp_only = _document(package)
    timestamp_only["creationInfo"] = {"created": "2027-01-01T00:00:00Z"}
    _write(source, timestamp_only)
    validate_source(source, review)
    _write(source, _document(_package(version="0.2.0")))
    with pytest.raises(ValueError, match="identity changed"):
        validate_source(source, review)


def test_release_review_resolves_raw_ci_inventory(tmp_path: Path) -> None:
    raw = _document(_package(license_name="NOASSERTION"))
    reviewed = _document(_package(license_name="MIT"))
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    _write(source, raw)
    _write(review, {"schema": 1, "package_set_sha256": package_set_digest(reviewed),
                    "reviewer": "fixture reviewer", "reviewed_at": "2027-01-01",
                    "packages": {"SPDXRef-Package-1": {
                        "name": "dispatchguard", "version": "0.1.0", "license": "MIT",
                        "evidence": "https://example.org/reviewed-license"}}})
    validate_source(source, review)
    assert json.loads(source.read_text()) == raw
    record = json.loads(review.read_text())
    record["packages"]["SPDXRef-Package-1"]["license"] = "Apache-2.0"
    _write(review, record)
    with pytest.raises(ValueError, match="not bound"):
        validate_source(source, review)


def test_development_inventory_checks_structure_without_human_review(tmp_path: Path) -> None:
    source = tmp_path / "source.json"
    _write(source, _document(_package(license_name="NOASSERTION")))
    validate_inventory(source)
    with pytest.raises(ValueError, match="review record is missing"):
        validate_source(source, tmp_path / "absent-review.json")
    _write(source, _document(_package(license_name="NOASSERTION", version="")))
    with pytest.raises(ValueError, match="unresolved package version"):
        validate_inventory(source)


@pytest.mark.parametrize("change,expected", [
    ({"licenseDeclared": "NOASSERTION"}, "unresolved source license"),
    ({"versionInfo": ""}, "unresolved package version"),
])
def test_source_rejects_unresolved_component(
    tmp_path: Path, change: dict[str, str], expected: str,
) -> None:
    package = _package() | change
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    _write(source, _document(package))
    _write(review, _review(source, package))
    with pytest.raises(ValueError, match=expected):
        validate_source(source, review)


def test_source_rejects_absent_benchmark_review(tmp_path: Path) -> None:
    package = _package(name="mcphub-transitive")
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    _write(source, _document(package))
    record = _review(source, package)
    record["packages"] = {}
    _write(review, record)
    with pytest.raises(ValueError, match="every source package"):
        validate_source(source, review)


def test_source_rejects_missing_evidence(tmp_path: Path) -> None:
    package = _package()
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    _write(source, _document(package))
    record = _review(source, package)
    record["packages"]["SPDXRef-Package-1"]["evidence"] = ""
    _write(review, record)
    with pytest.raises(ValueError, match="evidence is missing"):
        validate_source(source, review)


def test_shipped_rejects_benchmark_and_changed_artifact(tmp_path: Path) -> None:
    wheel, shipped = tmp_path / "candidate.whl", tmp_path / "shipped.json"
    _wheel(wheel)
    document = _document(_package())
    document["documentComment"] = (
        f"Artifact-specific shipped view for {wheel.name}; "
        f"sha256:{hashlib.sha256(wheel.read_bytes()).hexdigest()}."
    )
    _write(shipped, document)
    validate_shipped(wheel, shipped)
    document["packages"][0]["sourceInfo"] = "benchmark-only"
    _write(shipped, document)
    with pytest.raises(ValueError, match="non-shipped benchmark"):
        validate_shipped(wheel, shipped)
    document["packages"][0]["sourceInfo"] = ""
    _write(shipped, document)
    with ZipFile(wheel, "a") as archive:
        archive.writestr("dispatchguard/__init__.py", "# changed")
    with pytest.raises(ValueError, match="does not match candidate digest"):
        validate_shipped(wheel, shipped)


def test_invalid_spdx_version_blocks_source(tmp_path: Path) -> None:
    package = _package()
    source, review = tmp_path / "source.json", tmp_path / "review.json"
    document = _document(package)
    document["spdxVersion"] = "SPDX-2.2"
    _write(source, document)
    _write(review, _review(source, package))
    with pytest.raises(ValueError, match="expected SPDX-2.3"):
        validate_source(source, review)


def test_sdist_view_tracks_exact_source_archive(tmp_path: Path) -> None:
    sdist, shipped = tmp_path / "candidate.tar.gz", tmp_path / "shipped.json"
    metadata = tmp_path / "PKG-INFO"
    metadata.write_text("Name: dispatchguard\nLicense-Expression: Apache-2.0\n"
                        "License-File: LICENSE\n")
    with tarfile.open(sdist, "w:gz") as archive:
        archive.add(metadata, arcname="dispatchguard-0.1.0/PKG-INFO")
        archive.add("LICENSE", arcname="dispatchguard-0.1.0/LICENSE")
    document = _document(_package())
    document["documentComment"] = (
        f"Artifact-specific shipped view for {sdist.name}; "
        f"sha256:{hashlib.sha256(sdist.read_bytes()).hexdigest()}."
    )
    _write(shipped, document)
    validate_shipped(sdist, shipped)
    document["packages"][0]["licenseDeclared"] = "NOASSERTION"
    _write(shipped, document)
    with pytest.raises(ValueError, match="unresolved license"):
        validate_shipped(sdist, shipped)
