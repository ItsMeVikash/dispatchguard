"""Create a candidate-specific SPDX 2.3 view from a wheel or sdist."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tarfile
import tempfile
from email.parser import Parser
from pathlib import Path, PurePosixPath
from zipfile import ZipFile

from tests.benchmarks.check_wheel import check, check_sdist


def _sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _safe_name(name: str) -> bool:
    path = PurePosixPath(name)
    return not path.is_absolute() and ".." not in path.parts


def _extract(artifact: Path, destination: Path) -> None:
    if artifact.suffix == ".whl":
        check(artifact)
        with ZipFile(artifact) as archive:
            if any(not _safe_name(name) for name in archive.namelist()):
                raise ValueError("unsafe wheel member path")
            archive.extractall(destination)
    elif artifact.name.endswith(".tar.gz"):
        check_sdist(artifact)
        with tarfile.open(artifact, "r:gz") as archive:
            if any(not _safe_name(member.name) or not member.isfile() and not member.isdir()
                   for member in archive.getmembers()):
                raise ValueError("unsafe sdist member path or type")
            archive.extractall(destination, filter="data")
    else:
        raise ValueError("unsupported candidate artifact")


def generate(syft: Path, artifact: Path, output: Path) -> None:
    syft = syft.resolve(strict=True)
    if "Version:       1.58.0" not in subprocess.run(
        [str(syft), "version"], check=True, capture_output=True, text=True
    ).stdout:
        raise ValueError("Syft release differs from reviewed version 1.58.0")
    digest = _sha256(artifact.read_bytes())
    with tempfile.TemporaryDirectory(prefix="dispatchguard-artifact-sbom-") as temp:
        stage = Path(temp)
        _extract(artifact, stage)
        output.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [str(syft), f"dir:{stage}", "--source-name", artifact.name,
             "--source-version", digest, "-o", f"spdx-json={output}"],
            check=True, capture_output=True, text=True,
        )
        document = json.loads(output.read_text())
        document["documentComment"] = (
            f"Artifact-specific shipped view for {artifact.name}; sha256:{digest}. "
            "Source-tree development, test, and benchmark dependencies are not claimed as wheel contents."
        )
        if artifact.suffix == ".whl":
            metadata_path = next(stage.glob("*.dist-info/METADATA"), None)
            if metadata_path is None:
                raise ValueError("wheel metadata is missing")
            metadata = Parser().parsestr(metadata_path.read_text())
            document["documentComment"] += " External optional requirements (not embedded): " + json.dumps(
                metadata.get_all("Requires-Dist", []), sort_keys=True
            )
            sboms = list(stage.glob("*.dist-info/sboms/*.cyclonedx.json"))
            if len(sboms) != 1:
                raise ValueError("wheel lacks a unique embedded Rust dependency SBOM")
            components = json.loads(sboms[0].read_text()).get("components", [])
            existing = {(item.get("name"), item.get("versionInfo"))
                        for item in document.get("packages", [])}
            for component in components:
                key = (component.get("name"), component.get("version"))
                if key in existing or not all(key):
                    continue
                identifier = "SPDXRef-Rust-" + _sha256(repr(key).encode())[:16]
                licenses = component.get("licenses", [])
                declared = next((entry.get("expression") or entry.get("license", {}).get("id")
                                 for entry in licenses if isinstance(entry, dict)), None)
                package = {
                    "name": key[0], "SPDXID": identifier, "versionInfo": key[1],
                    "downloadLocation": "NOASSERTION", "filesAnalyzed": False,
                    "licenseConcluded": "NOASSERTION",
                    "licenseDeclared": declared or "NOASSERTION",
                    "copyrightText": "NOASSERTION",
                    "sourceInfo": "Embedded Rust component from the candidate wheel's maturin SBOM",
                }
                for item in component.get("hashes", []):
                    if item.get("alg") == "SHA-256" and item.get("content"):
                        package["checksums"] = [{"algorithm": "SHA256", "checksumValue": item["content"]}]
                        break
                document.setdefault("packages", []).append(package)
                document.setdefault("relationships", []).append({
                    "spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES",
                    "relatedSpdxElement": identifier,
                })
                existing.add(key)
        output.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--syft", type=Path, required=True)
    parser.add_argument("--artifact", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    generate(args.syft, args.artifact, args.output)


if __name__ == "__main__":
    main()
