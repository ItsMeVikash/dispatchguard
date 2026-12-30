"""The test-only reference records observation without claiming guard parity."""

from reference.execution_baseline import execute_once


def test_local_success_and_lost_response() -> None:
    calls = 0

    def target(amount: int) -> int:
        nonlocal calls
        calls += 1
        if calls == 2:
            raise TimeoutError("response lost after effect")
        return amount

    assert execute_once(target, {"amount": 3}).status == "CONFIRMED"
    assert execute_once(target, {"amount": 3}).status == "UNKNOWN"
    assert calls == 2
