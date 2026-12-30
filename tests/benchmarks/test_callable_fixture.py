"""Correctness checks are deterministic and do not gate on wall-clock timing."""

from tests.benchmarks.fixture import ARGUMENTS, EffectFixture


def test_fixture_counts_effect_before_lost_response() -> None:
    fixture = EffectFixture(lose_response=True)
    try:
        fixture.target(**ARGUMENTS)
    except TimeoutError:
        pass
    assert fixture.calls == 1
    assert fixture.effects == 3
