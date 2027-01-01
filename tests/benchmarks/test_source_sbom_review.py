"""A review can resolve scanner-unknown licenses without changing known claims."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

from tests.benchmarks.generate_source_sbom import apply_reviewed_licenses


def _review(path: Path, *, name: str = "example", license_name: str = "MIT") -> None:
    path.write_text(json.dumps({"packages": {"SPDXRef-Package-1": {
        "name": name, "version": "1.0", "license": license_name,
        "evidence": "https://example.org/license"}}}))


def test_review_fills_only_unknown_license(tmp_path: Path) -> None:
    review = tmp_path / "review.json"
    _review(review)
    package: dict[str, Any] = {"SPDXID": "SPDXRef-Package-1", "name": "example",
                               "versionInfo": "1.0", "licenseDeclared": "NOASSERTION"}
    document: dict[str, Any] = {"packages": [package]}
    apply_reviewed_licenses(document, review)
    assert package["licenseDeclared"] == "MIT"


def test_review_rejects_changed_identity_or_known_license(tmp_path: Path) -> None:
    review = tmp_path / "review.json"
    _review(review)
    package = {"SPDXID": "SPDXRef-Package-1", "name": "changed",
               "versionInfo": "1.0", "licenseDeclared": "NOASSERTION"}
    with pytest.raises(ValueError, match="identity changed"):
        apply_reviewed_licenses({"packages": [package]}, review)
    package["name"] = "example"
    package["licenseDeclared"] = "Apache-2.0"
    with pytest.raises(ValueError, match="conflicts"):
        apply_reviewed_licenses({"packages": [package]}, review)
