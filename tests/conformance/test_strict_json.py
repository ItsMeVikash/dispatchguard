"""Strict JSON boundary vectors that cross Python and Rust."""

import asyncio
from pathlib import Path

import pytest
from dispatchguard import InvalidInvocationError, Runtime, ToolContract


@pytest.mark.parametrize("payload", [
    b'{"a":1,"a":2}', b'{"a":{"b":1,"b":2}}', b'{"a":NaN}',
    b'{"a":Infinity}', b'{"a":9007199254740992}',
])
def test_rejected_vectors(tmp_path: Path, payload: bytes) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    with pytest.raises(InvalidInvocationError) as error:
        runtime._native.validate(payload)
    assert error.value.code == "INVALID_INVOCATION"


@pytest.mark.parametrize("payload", [
    b'{"a":9007199254740991}', b'{"a":"9007199254740992"}',
    b'{"a":1e-100}', b'{"a":{"b":1}}',
])
def test_accepted_vectors(tmp_path: Path, payload: bytes) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    runtime._native.validate(payload)


@pytest.mark.parametrize("raw", [
    '{"a":1,"a":2}', '{"a":NaN}', '{"a":Infinity}',
    '{"a":9007199254740992}', "[" * 64 + "0" + "]" * 64,
    " " * (1_048_576 + 1),
])
def test_framework_raw_entry_rejects_without_target(tmp_path: Path, raw: str) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    calls = 0

    def target(**_: object) -> None:
        nonlocal calls
        calls += 1

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True,
    ), target, allowed_principals={"alice"})
    with pytest.raises(InvalidInvocationError):
        asyncio.run(runtime.validate_framework_json(raw))
    assert calls == 0


def test_framework_large_integer_string_is_accepted(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    asyncio.run(runtime.validate_framework_json('{"a":"9007199254740992"}'))
