"""Inspect candidate wheel/sdist contents and license metadata before release."""

from __future__ import annotations

import argparse
import tarfile
from email.parser import Parser
from pathlib import Path
from zipfile import ZipFile

FORBIDDEN = ("reference/", "benchmarks/", "dataoad/", "mcphub/", "bench_probe", "fault_injection")
FORBIDDEN_NATIVE_MARKERS = (
    b"benchmark_ffi_roundtrip", b"benchmark_contract_hashes", b"benchmark_local_checks",
)


def _metadata_valid(raw: bytes) -> None:
    metadata = Parser().parsestr(raw.decode("utf-8"))
    if metadata.get("Name") != "dispatchguard":
        raise ValueError("candidate name differs from dispatchguard")
    if metadata.get("License-Expression") != "Apache-2.0":
        raise ValueError("candidate lacks Apache-2.0 SPDX metadata")
    if metadata.get("License-File") != "LICENSE":
        raise ValueError("candidate lacks LICENSE metadata")


def _license_matches(raw: bytes) -> bool:
    # Windows checkouts may use CRLF; only that line-ending change is allowed.
    return raw.replace(b"\r\n", b"\n") == Path("LICENSE").read_bytes().replace(b"\r\n", b"\n")


def check(wheel: Path) -> None:
    with ZipFile(wheel) as archive:
        names = archive.namelist()
        metadata_files = [name for name in names if name.endswith(".dist-info/METADATA")]
        license_files = [name for name in names if name.endswith(".dist-info/licenses/LICENSE")]
        if len(metadata_files) != 1 or len(license_files) != 1:
            raise ValueError("candidate wheel lacks unique metadata or license file")
        _metadata_valid(archive.read(metadata_files[0]))
        if not _license_matches(archive.read(license_files[0])):
            raise ValueError("candidate wheel license differs from source")
        native_modules = [name for name in names if name.endswith((".so", ".pyd"))]
        markers = [marker.decode() for name in native_modules
                   for marker in FORBIDDEN_NATIVE_MARKERS if marker in archive.read(name)]
    leaking = [name for name in names if any(fragment in name for fragment in FORBIDDEN)]
    if leaking or markers:
        raise ValueError(f"test-only content in wheel: files={leaking}, native={markers}")


def check_sdist(sdist: Path) -> None:
    with tarfile.open(sdist, "r:gz") as archive:
        names = archive.getnames()
        metadata_files = [name for name in names if name.endswith("/PKG-INFO")]
        license_files = [name for name in names if name.endswith("/LICENSE")]
        if len(metadata_files) != 1 or len(license_files) != 1:
            raise ValueError("candidate sdist lacks unique metadata or license file")
        metadata_member = archive.extractfile(metadata_files[0])
        license_member = archive.extractfile(license_files[0])
        if metadata_member is None or license_member is None:
            raise ValueError("candidate sdist metadata cannot be read")
        _metadata_valid(metadata_member.read())
        if not _license_matches(license_member.read()):
            raise ValueError("candidate sdist license differs from source")
    leaking = [name for name in names if any(fragment in name for fragment in FORBIDDEN)]
    if leaking:
        raise ValueError(f"test-only content in sdist: files={leaking}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifact", type=Path, nargs="+")
    args = parser.parse_args()
    for artifact in args.artifact:
        if artifact.suffix == ".whl":
            check(artifact)
        elif artifact.name.endswith(".tar.gz"):
            check_sdist(artifact)
        else:
            raise ValueError(f"unsupported candidate suffix: {artifact.suffix}")


if __name__ == "__main__":
    main()
