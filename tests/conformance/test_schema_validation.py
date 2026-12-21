"""Shared Draft 2020-12 admission vectors through the Python-facing runtime."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path
from typing import Any

import pytest
from dispatchguard import HostContext, InvalidContractError, Runtime, ToolContract

VECTORS: dict[str, Any] = json.loads((Path(__file__).parent / "vectors" /
                                      "schema_validation.json").read_text(encoding="utf-8"))


def make_runtime(root: Path) -> Runtime:
    root.mkdir()
    key = root / "key"
    key.write_bytes(b"K" * 32)
    return Runtime(root / "journal.sqlite", "key-1", key, set())


@pytest.mark.parametrize("case", VECTORS["cases"], ids=lambda case: str(case["name"]))
def test_shared_schema_case(tmp_path: Path, case: dict[str, Any]) -> None:
    runtime = make_runtime(tmp_path / "runtime")
    calls = 0

    def target(**_: object) -> None:
        nonlocal calls
        calls += 1

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=case["schema"],
    ), target, allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", case["arguments"],
                                        HostContext("alice", "agent", "tenant")))
    assert (result.state == "SUCCEEDED") is case["valid"]
    assert calls == int(case["valid"])
    if not case["valid"]:
        assert result.state == "REJECTED_INVALID"
        assert result.reason_code == "INVALID_INVOCATION"


@pytest.mark.parametrize("schema", VECTORS["invalid_schemas"])
def test_invalid_schema_not_registered(tmp_path: Path, schema: dict[str, object]) -> None:
    runtime = make_runtime(tmp_path / "runtime")
    with pytest.raises(InvalidContractError):
        runtime.register(ToolContract(
            id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
            contract_version="1", owner="tests", input_schema=schema,
        ), lambda **_: None, allowed_principals={"alice"})
