"""Candidate checks reject misleading or test-only release artifacts."""

from __future__ import annotations

import tarfile
from pathlib import Path
from zipfile import ZipFile

import pytest

from tests.benchmarks.check_wheel import check, check_sdist

METADATA = b"Name: dispatchguard\nLicense-Expression: Apache-2.0\nLicense-File: LICENSE\n"


def _wheel(path: Path, *, metadata: bytes = METADATA,
           extra_name: str | None = None, native: bytes = b"") -> None:
    with ZipFile(path, "w") as archive:
        archive.writestr("dispatchguard-0.1.0.dist-info/METADATA", metadata)
        archive.writestr("dispatchguard-0.1.0.dist-info/licenses/LICENSE",
                         Path("LICENSE").read_bytes())
        if extra_name is not None:
            archive.writestr(extra_name, b"fixture")
        if native:
            archive.writestr("dispatchguard/_native.so", native)


def test_wheel_rejects_missing_license_metadata(tmp_path: Path) -> None:
    wheel = tmp_path / "candidate.whl"
    _wheel(wheel, metadata=b"Name: dispatchguard\n")
    with pytest.raises(ValueError, match="SPDX metadata"):
        check(wheel)


@pytest.mark.parametrize("extra_name,native", [
    ("reference/execution_baseline.py", b""),
    ("dispatchguard/benchmarks/probe.py", b""),
    (None, b"benchmark_local_checks"),
    ("dispatchguard/fault_injection.py", b""),
])
def test_wheel_rejects_test_only_content(
    tmp_path: Path, extra_name: str | None, native: bytes,
) -> None:
    wheel = tmp_path / "candidate.whl"
    _wheel(wheel, extra_name=extra_name, native=native)
    with pytest.raises(ValueError, match="test-only content"):
        check(wheel)


def test_sdist_rejects_missing_license(tmp_path: Path) -> None:
    sdist = tmp_path / "candidate.tar.gz"
    with tarfile.open(sdist, "w:gz") as archive:
        metadata = tmp_path / "PKG-INFO"
        metadata.write_bytes(METADATA)
        archive.add(metadata, arcname="dispatchguard-0.1.0/PKG-INFO")
    with pytest.raises(ValueError, match="license file"):
        check_sdist(sdist)
