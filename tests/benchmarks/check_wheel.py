"""Fail if test-only benchmarks or external comparators enter a release wheel."""

from __future__ import annotations

import argparse
from pathlib import Path
from zipfile import ZipFile

FORBIDDEN = ("reference/", "benchmarks/", "dataoad/", "mcphub/", "bench_probe")
FORBIDDEN_NATIVE_MARKERS = (
    b"benchmark_ffi_roundtrip", b"benchmark_contract_hashes", b"benchmark_local_checks",
)


def check(wheel: Path) -> None:
    with ZipFile(wheel) as archive:
        names = archive.namelist()
        native_modules = [name for name in names if name.endswith((".so", ".pyd"))]
        markers = [marker.decode() for name in native_modules
                   for marker in FORBIDDEN_NATIVE_MARKERS if marker in archive.read(name)]
    leaking = [name for name in names if any(fragment in name for fragment in FORBIDDEN)]
    if leaking or markers:
        raise ValueError(f"test-only content in wheel: files={leaking}, native={markers}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wheel", type=Path, nargs="+")
    args = parser.parse_args()
    for wheel in args.wheel:
        check(wheel)


if __name__ == "__main__":
    main()
