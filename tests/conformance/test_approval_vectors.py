"""Shared approval vectors checked by the independent Python reference."""

import json
from pathlib import Path

from reference.approval import arguments_hash, token

VECTOR = json.loads((Path(__file__).parent / "vectors" / "approval.json")
                    .read_text(encoding="utf-8"))


def test_exact_token_and_argument_hmac() -> None:
    root = bytes.fromhex(VECTOR["root_key_hex"])
    assert arguments_hash(root, VECTOR["arguments"]) == VECTOR["expected_arguments_hash"]
    assert arguments_hash(root, {"a": 1, "b": 2}) == VECTOR["expected_arguments_hash"]
    assert token(root, VECTOR["claims"]) == VECTOR["expected_token"]
