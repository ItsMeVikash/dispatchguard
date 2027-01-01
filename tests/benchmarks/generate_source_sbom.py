"""Build a test-only SPDX inventory from reviewed local dependency snapshots."""

from __future__ import annotations

import argparse
import hashlib
import importlib.metadata
import json
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
COMPARATORS = json.loads((ROOT / "tests/benchmarks/comparators.json").read_text())
DATAOAD_LOCK = json.loads((ROOT / "tests/benchmarks/dataoad-lock.json").read_text())
REQUIRED_PYTHON = ("mcp", "pydantic-ai-slim", "rfc8785", "maturin", "pytest", "ruff", "mypy")


def apply_reviewed_licenses(document: dict[str, Any], review: Path) -> None:
    """Fill only scanner-unknown licenses from the separately reviewed record."""
    if not review.is_file():
        return
    record = json.loads(review.read_text())
    entries = record.get("packages", {})
    if not isinstance(entries, dict):
        raise TypeError("review package records must be an object")
    for package in document.get("packages", []):
        entry = entries.get(package["SPDXID"])
        if entry is None:
            continue
        if entry.get("name") != package.get("name") or entry.get("version") != package.get("versionInfo"):
            raise ValueError(f"reviewed package identity changed: {package['SPDXID']}")
        if package.get("licenseDeclared") == "NOASSERTION":
            package["licenseDeclared"] = entry.get("license", "NOASSERTION")
        elif entry.get("license") != package.get("licenseDeclared"):
            raise ValueError(f"review conflicts with scanner declaration: {package['SPDXID']}")


def _run(*args: str, cwd: Path | None = None) -> str:
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True,
                          text=True).stdout.strip()


def _verified_checkout(path: Path, revision: str) -> None:
    if _run("git", "rev-parse", "HEAD", cwd=path) != revision:
        raise ValueError(f"comparator checkout is not pinned: {path.name}")


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def generate(syft: Path, dataoad: Path, mcphub: Path, output: Path,
             review: Path | None = None) -> None:
    syft = syft.resolve(strict=True)
    if "Version:       1.58.0" not in _run(str(syft), "version"):
        raise ValueError("Syft release differs from reviewed version 1.58.0")
    _verified_checkout(dataoad, COMPARATORS["comparators"]["dataoad"]["revision"])
    _verified_checkout(mcphub, COMPARATORS["comparators"]["mcphub"]["revision"])
    if _run("git", "hash-object", "pyproject.toml", cwd=dataoad) != DATAOAD_LOCK["pyproject_git_blob_sha1"]:
        raise ValueError("Dataoad manifest differs from its comparator lock")
    dataoad_manifest = tomllib.loads((dataoad / "pyproject.toml").read_text())
    if dataoad_manifest["project"]["dependencies"] != DATAOAD_LOCK["runtime_dependencies"]:
        raise ValueError("Dataoad runtime dependencies differ from its comparator lock")
    if not (mcphub / "pnpm-lock.yaml").is_file():
        raise ValueError("pinned MCPHub dependency lock is missing")
    for name in REQUIRED_PYTHON:
        importlib.metadata.version(name)
    with tempfile.TemporaryDirectory(prefix="dispatchguard-sbom-") as temp:
        stage = Path(temp)
        shutil.copy2(ROOT / "Cargo.lock", stage / "Cargo.lock")
        shutil.copy2(ROOT / "pyproject.toml", stage / "pyproject.toml")
        (stage / "dataoad").mkdir()
        shutil.copy2(dataoad / "pyproject.toml", stage / "dataoad/pyproject.toml")
        (stage / "mcphub").mkdir()
        shutil.copy2(mcphub / "pnpm-lock.yaml", stage / "mcphub/pnpm-lock.yaml")
        frozen = _run(sys.executable, "-m", "pip", "freeze", "--all")
        (stage / "requirements.txt").write_text(frozen + "\n")
        output.parent.mkdir(parents=True, exist_ok=True)
        _run(str(syft), f"dir:{stage}", "--source-name", "dispatchguard-source",
             "--source-version", tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["version"],
             "-o", f"spdx-json={output}")
        document = json.loads(output.read_text())
        sources = {
            "dispatchguard_commit": _run("git", "rev-parse", "HEAD", cwd=ROOT),
            "cargo_lock_sha256": _sha256(ROOT / "Cargo.lock"),
            "python_freeze_sha256": _sha256(stage / "requirements.txt"),
            "dataoad_revision": DATAOAD_LOCK["revision"],
            "dataoad_manifest_blob_sha1": DATAOAD_LOCK["pyproject_git_blob_sha1"],
            "mcphub_revision": COMPARATORS["comparators"]["mcphub"]["revision"],
            "mcphub_lock_sha256": _sha256(mcphub / "pnpm-lock.yaml"),
        }
        document["documentComment"] = "Source inventory; not a shipped-artifact SBOM. " + json.dumps(sources, sort_keys=True)
        for package in document.get("packages", []):
            info = package.get("sourceInfo", "")
            if "/mcphub/pnpm-lock.yaml" in info or "/dataoad/pyproject.toml" in info:
                package["sourceInfo"] = info + "; dependency class: benchmark-only"
            elif "/requirements.txt" in info:
                package["sourceInfo"] = info + "; dependency class: resolved Python development/optional/test environment"
            elif "/Cargo.lock" in info:
                package["sourceInfo"] = info + "; dependency class: Rust lockfile (runtime/build/test)"
        if review is not None:
            apply_reviewed_licenses(document, review)
        output.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--syft", type=Path, required=True)
    parser.add_argument("--dataoad", type=Path, required=True)
    parser.add_argument("--mcphub", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--review", type=Path)
    args = parser.parse_args()
    generate(args.syft, args.dataoad, args.mcphub, args.output, args.review)


if __name__ == "__main__":
    main()
