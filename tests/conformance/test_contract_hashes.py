"""Shared fingerprint vectors for the independent test-only Python reference."""

import json
from pathlib import Path

import pytest
from dispatchguard import HostContext

from reference.contract_hashes import compute_contract_hashes

VECTORS = json.loads(
    (Path(__file__).parent / "vectors" / "contract_hashes.json").read_text(encoding="utf-8")
)


@pytest.mark.parametrize("case", VECTORS["accepted"], ids=lambda case: case["name"])
def test_accepted_contract_hash_vector(case: dict[str, object]) -> None:
    assert compute_contract_hashes(str(case["input"]).encode()) == case["expected"]


@pytest.mark.parametrize("case", VECTORS["rejected"], ids=lambda case: case["name"])
def test_rejected_contract_hash_vector(case: dict[str, object]) -> None:
    with pytest.raises(ValueError, match="invalid tool contract"):
        compute_contract_hashes(str(case["input"]).encode())


def test_correlation_context_is_separate_from_reference_contract_hash_inputs() -> None:
    host = HostContext("alice", "agent", "tenant", correlation_id="private-correlation")
    assert host.correlation_id == "private-correlation"
    base, reordered = VECTORS["accepted"][:2]
    assert compute_contract_hashes(str(base["input"]).encode()) == (
        compute_contract_hashes(str(reordered["input"]).encode())
    )
