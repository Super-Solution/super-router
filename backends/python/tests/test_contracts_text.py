# SPDX-License-Identifier: Apache-2.0
"""Every case in conformance/text.v1.json: raw JSON text, with the spellings a file of parsed values cannot carry
(escapes, exponents, key case, lone surrogates)."""

import json
from pathlib import Path

import pytest

from super_router import RouterError
from super_router.contracts import canonical, parse_invocation, parse_service

DATA = json.loads((Path(__file__).resolve().parents[3] / "conformance" / "text.v1.json").read_text())


def _parse(parser, text):
    try:
        return parser(json.loads(text))
    except RouterError as error:
        assert (error.code, error.status) == ("invalid_request", 400)
        return None


@pytest.mark.parametrize("case", DATA["invocation"], ids=lambda c: c["name"])
def test_invocation_text(case):
    parsed = _parse(parse_invocation, case["text"])
    expect = case["expect"]
    assert (parsed is not None) == bool(expect.get("ok"))
    if parsed is None:
        return
    if "canonical_contains" in expect:
        assert expect["canonical_contains"] in canonical(parsed)
    for key in ("max_output_tokens", "timeout_ms"):
        if f"limits.{key}" in expect:
            assert parsed["limits"][key] == expect[f"limits.{key}"]


@pytest.mark.parametrize("case", DATA["service"], ids=lambda c: c["name"])
def test_service_text(case):
    assert (_parse(parse_service, case["text"]) is not None) == bool(case["expect"].get("ok"))


def test_counts():
    assert len(DATA["invocation"]) >= 30 and len(DATA["service"]) >= 7
