"""Trusted MCP configuration is a stable host-owned snapshot."""

from dataclasses import FrozenInstanceError

import pytest
from dispatchguard import McpServerConfig, McpToolPolicy


def test_mcp_config_copies_authority_sets_and_policy_mapping() -> None:
    principals = {"alice"}
    reviewers = {"reviewer"}
    headers = {("/region", "Mcp-Param-Region")}
    policies = {"search": McpToolPolicy()}
    config = McpServerConfig(
        server_id="server", tenant_id="tenant", endpoint="https://example.test/mcp",
        target_identifier="target-v1", allowed_principals=principals,
        allowed_reviewers=reviewers, allowed_headers=headers,
        tool_policies=policies, credential_provider=dict,
    )
    principals.add("attacker")
    reviewers.add("attacker")
    headers.add(("/secret", "Mcp-Param-Secret"))
    policies["other"] = McpToolPolicy(effect="WRITE")
    assert config.allowed_principals == {"alice"}
    assert config.allowed_reviewers == {"reviewer"}
    assert config.allowed_headers == {("/region", "Mcp-Param-Region")}
    assert set(config.tool_policies) == {"search"}
    with pytest.raises(FrozenInstanceError):
        config.endpoint = "https://attacker.test/mcp"  # type: ignore[misc]
    with pytest.raises(TypeError):
        config.tool_policies["other"] = McpToolPolicy()  # type: ignore[index]
