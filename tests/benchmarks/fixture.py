"""Deterministic, local effect fixture shared by callable benchmark lanes."""

from __future__ import annotations

from dataclasses import dataclass

ARGUMENTS: dict[str, int] = {"amount": 3}
TENANT = "benchmark-tenant"
PRINCIPAL = "benchmark-principal"
SCOPE = "benchmark-action"


@dataclass
class EffectFixture:
    calls: int = 0
    effects: int = 0
    lose_response: bool = False

    def target(self, amount: int) -> int:
        self.calls += 1
        self.effects += amount
        if self.lose_response:
            raise TimeoutError("benchmark response lost after local effect")
        return self.effects
