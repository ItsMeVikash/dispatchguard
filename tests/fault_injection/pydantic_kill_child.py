"""Child process for the guarded framework journal-kill test."""

from __future__ import annotations

import asyncio
import sys
from pathlib import Path
from typing import Any

from dispatchguard import HostContext, Runtime, ToolContract
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, ToolCallPart
from pydantic_ai.models.function import FunctionModel


async def main(journal: Path, key: Path) -> None:
    runtime = await Runtime.open(journal, "key-1", key, set())
    runtime.register(ToolContract(
        id="charge", name="Charge", source_type="PYTHON_CALLABLE",
        source_id="charge", contract_version="1", owner="tests",
        input_schema=True, effect="WRITE",
    ), lambda amount: (value for value in [amount]), allowed_principals={"alice"})

    async def model(messages: Any, info: Any) -> ModelResponse:
        return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

    guarded = await GuardedAgent.create(
        runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
        FunctionModel(model),
    )
    await guarded.run("go")


if __name__ == "__main__":
    asyncio.run(main(Path(sys.argv[1]), Path(sys.argv[2])))
