# SPDX-License-Identifier: Apache-2.0
"""Offering selection, ported from `route` in the TypeScript reference (packages/core).

Hard limits first, then weighted scoring, ordered by score and then by id. It reproduces every
case in conformance/routing.v1.json, including the exact IEEE-754 scores. Offering ids must sort
the same byte-wise as in TypeScript (use [a-z0-9]).
"""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any

from .pricing import bound, charge

MEDIA_KEYS = ("images", "video_ms", "audio_ms", "tasks")
_KIND_METER = {"image": "images", "video": "video_ms", "audio": "audio_ms", "task": "tasks"}


THINKING_WIRE = "anthropic.output_config.effort"
"""The wire whose adapter turns thinking on with the effort: the Anthropic adapter sends
``thinking: {type: "adaptive"}`` next to ``output_config.effort``, and only when the request carries ``reasoning``."""


def rejected_param(offering: Mapping[str, Any], invocation: Mapping[str, Any]) -> str | None:
    """The first sampling control the call sets that the offering refuses (``rejects``, in its order), or None. It
    applies with or without ``reasoning``: the offering data says the model refuses the control outright."""
    sampling = invocation.get("sampling") or {}
    return next((p for p in offering.get("rejects", ()) if p in sampling), None)


def thinking_sampling_conflict(invocation: Mapping[str, Any]) -> str | None:
    """The sampling control a request with ``reasoning`` cannot send on :data:`THINKING_WIRE`, or None.

    While thinking is on, Anthropic refuses ``temperature`` (any value) and accepts ``top_p`` only from 0.95 to 1 (the
    contract has no ``top_k``, which thinking also refuses). Newer models refuse any non-default sampling with or
    without thinking; that is per-model and stays the upstream's 400. Keyed on the wire, never on a model name.
    https://platform.claude.com/docs/en/build-with-claude/thinking ("Limits and feature compatibility", "Sampling
    parameters"); https://platform.claude.com/docs/en/build-with-claude/extended-thinking;
    https://platform.claude.com/docs/en/build-with-claude/effort
    """
    sampling = invocation.get("sampling") or {}
    if "temperature" in sampling:
        return "temperature"
    if "top_p" in sampling and sampling["top_p"] < 0.95:
        return "top_p"
    return None


def forces_tool_choice(invocation: Mapping[str, Any]) -> bool:
    """Whether the call forces a tool (``tool_choice`` ``"required"`` or a named tool). Anthropic refuses thinking
    together with a forced tool choice and the Anthropic adapter turns adaptive thinking on with every effort, so
    :data:`THINKING_WIRE` offerings cannot serve such a call. Keyed on the wire, never on a model name.
    https://platform.claude.com/docs/en/build-with-claude/extended-thinking (Feature compatibility)"""
    choice = invocation["input"].get("tool_choice")
    return choice is not None and choice not in ("auto", "none")


def thinking_tool_choice_message(invocation: Mapping[str, Any]) -> str:
    """The 422 message when no offering is left because of :func:`forces_tool_choice`."""
    effort = invocation["reasoning"]["effort"]
    return (
        f'a forced tool choice is not supported with reasoning effort "{effort}" '
        "by any eligible offering of this service"
    )


def thinking_sampling_message(invocation: Mapping[str, Any]) -> str:
    """The 422 message when no offering is left because of :func:`thinking_sampling_conflict`."""
    effort = invocation["reasoning"]["effort"]
    if thinking_sampling_conflict(invocation) == "temperature":
        return (
            f'sampling parameter "temperature" is not supported with reasoning effort "{effort}" '
            "by any eligible offering of this service"
        )
    return (
        f'sampling parameter "top_p" below 0.95 is not supported with reasoning effort "{effort}" '
        "by any eligible offering of this service"
    )


@dataclass
class Candidate:
    offering: Mapping[str, Any]
    cost: int
    score: float


def _invocation_bound(invocation: Mapping[str, Any], max_input: int, price: Mapping[str, Any]) -> int:
    limits = invocation["limits"]
    if not invocation["input"].get("task"):
        return bound(max_input, limits["max_output_tokens"], price)
    usage = {"input": 0, "cached": 0, "cache_write": 0, "output": 0}
    usage.update(limits.get("max_usage") or {})
    return charge(usage, price)


def route(service: Mapping[str, Any], invocation: Mapping[str, Any]) -> tuple[list[Candidate], list[dict[str, str]]]:
    """Return (candidates best first, excluded with reasons). May raise RouterError from pricing."""
    task = invocation["input"].get("task")
    task_kind = task["kind"] if task else None
    limits = invocation["limits"]
    max_provider_cost = int(service["max_provider_cost"])
    cost_scale = int(service["cost_scale"])
    weights = service["weights"]
    unknown = service["unknown_score"]
    candidates: list[Candidate] = []
    excluded: list[dict[str, str]] = []
    for o in service["offerings"]:
        reason = ""
        if o.get("task_kind") != task_kind or service.get("task_kind") != task_kind:
            reason = "task_kind_mismatch"
        elif not o["enabled"]:
            reason = "disabled"
        elif service["mode"] == "specific" and o["model"] != service.get("model"):
            reason = "model_mismatch"
        elif o["region"] not in service["regions"]:
            reason = "region_mismatch"
        elif any(x not in o["labels"] for x in service["required_labels"]):
            reason = "label_mismatch"
        elif limits["max_output_tokens"] > o["max_output_tokens"]:
            reason = "output_limit"
        elif "reasoning" in invocation and invocation["reasoning"]["effort"] not in (o.get("reasoning") or {}).get(
            "levels", ()
        ):
            reason = "reasoning_unsupported"
        elif rejected_param(o, invocation) is not None:
            reason = "parameter_rejected"
        elif (
            "reasoning" in invocation
            and o["reasoning"]["wire"] == THINKING_WIRE
            and thinking_sampling_conflict(invocation) is not None
        ):
            reason = "reasoning_sampling_conflict"
        elif "reasoning" in invocation and o["reasoning"]["wire"] == THINKING_WIRE and forces_tool_choice(invocation):
            reason = "reasoning_tool_choice_conflict"
        if not reason and task:
            key = _KIND_METER[task["kind"]]
            units = (limits.get("max_usage") or {}).get(key)
            offered = (o.get("max_usage") or {}).get(key, 0)
            media = o["price"].get("media") or {}
            if not units or units > offered or not media.get(key):
                reason = "meter_limit"
        cost = 0
        if not reason:
            cost = _invocation_bound(invocation, o["max_input_tokens"], o["price"])
            if cost > max_provider_cost:
                reason = "budget_exceeded"
        if reason:
            excluded.append({"id": o["id"], "reason": reason})
            continue
        # Number(bigint) rounds to nearest even, exactly like float(int).
        ratio = float((cost * 1_000_000) // cost_scale) / 1_000_000
        latency_ms = o.get("latency_ms")
        latency = unknown if latency_ms is None else 1 - min(1, latency_ms / service["latency_scale_ms"])
        reliability = o.get("reliability")
        quality = o.get("quality")
        score = (
            weights["cost"] * (1 - min(1, ratio))
            + weights["latency"] * latency
            + weights["reliability"] * (unknown if reliability is None else reliability)
            + weights["quality"] * (unknown if quality is None else quality)
        )
        candidates.append(Candidate(o, cost, score))
    candidates.sort(key=lambda c: (-c.score, c.offering["id"]))
    return candidates, excluded
