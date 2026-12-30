"""Incomplete measurements cannot become reported metrics."""

import pytest

from tests.benchmarks.report import summarize


def test_report_rejects_missing_comparator() -> None:
    with pytest.raises(ValueError, match="incomplete benchmark matrix"):
        summarize({"schema": 1, "kind": "callable_raw_samples",
                   "samples_per_lane": 1, "rows": []})
