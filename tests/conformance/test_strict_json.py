"""Strict JSON boundary vectors that cross Python and Rust."""

from pathlib import Path

import pytest
from dispatchguard import InvalidInvocationError, Runtime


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
