"""Fixed canonical byte vectors for the test-only Python reference."""

import json
from pathlib import Path

import pytest

from reference.canonical import canonicalize_strict_json

VECTORS = json.loads((Path(__file__).parent / "vectors/canonical_json.json").read_text(encoding="utf-8"))


@pytest.mark.parametrize("vector", VECTORS["accepted"], ids=lambda vector: vector["name"])
def test_accepted_vectors(vector: dict[str, str]) -> None:
    assert canonicalize_strict_json(vector["input"].encode()) == vector["canonical"].encode()


@pytest.mark.parametrize("vector", VECTORS["rejected"], ids=lambda vector: vector["name"])
def test_rejected_vectors(vector: dict[str, str]) -> None:
    with pytest.raises(ValueError, match="^invalid JSON input$"):
        canonicalize_strict_json(vector["input"].encode())
