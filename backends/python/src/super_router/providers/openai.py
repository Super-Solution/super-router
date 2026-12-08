# SPDX-License-Identifier: Apache-2.0
"""Provider for the OpenAI Responses API. It streams text, normalises usage into router meters and classifies
failures: a definitive rejection (the provider certainly did no work) lets the router try the next offering,
anything uncertain keeps the reservation pending."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator, Mapping
from typing import Any

import httpx

from ..contracts import Delta, Done, ProviderError, ProviderEvent, Usage, valid_meters
from ._http import KeySource, as_dict, counter, delta_text, make_client, open_stream, resolve_key


class OpenAIProvider:
    """``key`` is a string or a function read on every call, so it can rotate; an empty key is a definitive failure.
    ``base_url`` points at an OpenAI-compatible server. Pass ``client`` for proxies, tracing or tests."""

    # The Responses API has no stop sequences and no seed: a request that asks for them is refused before reserving.
    capabilities = frozenset({"temperature", "top_p", "reasoning_effort", "structured_output"})
    reasoning_wires = ("openai.reasoning.effort",)
    """The only reasoning wire this adapter writes; which levels a model accepts is data on the offering."""

    def __init__(
        self,
        key: KeySource | None,
        base_url: str = "https://api.openai.com",
        client: httpx.AsyncClient | None = None,
    ) -> None:
        self._key = key
        self._base = base_url.rstrip("/")
        self._client, self._owns = make_client(client)

    async def aclose(self) -> None:
        if self._owns:
            await self._client.aclose()

    async def invoke(self, invocation: Mapping[str, Any], offering: Mapping[str, Any]) -> AsyncIterator[ProviderEvent]:
        if invocation["input"].get("task"):
            raise ProviderError(True, False, "unsupported_task")
        if "reasoning" in invocation and (offering.get("reasoning") or {}).get("wire") != "openai.reasoning.effort":
            raise ProviderError(True, False, "unsupported_capability")
        key = resolve_key(self._key)
        if not key:
            raise ProviderError(True, False, "credentials_missing")
        body = {
            "model": offering["upstream_model"],
            "input": invocation["input"]["messages"],
            "max_output_tokens": invocation["limits"]["max_output_tokens"],
            "store": False,
            "stream": True,
        }
        sampling = invocation.get("sampling", {})
        for name in ("temperature", "top_p"):
            if name in sampling:
                body[name] = sampling[name]
        # reasoning_effort (a capability of this provider) and reasoning (offering data, routed by level) are exclusive
        # and land on the same field.
        if "reasoning_effort" in invocation:
            body["reasoning"] = {"effort": invocation["reasoning_effort"]}
        if "reasoning" in invocation:
            body["reasoning"] = {"effort": invocation["reasoning"]["effort"]}
        if "response_format" in invocation:
            # Always strict: the router promises the schema is enforced. Strict mode only takes schemas that list every
            # property and close additionalProperties; the API refuses others with a 400 (a refused request).
            spec = invocation["response_format"]["json_schema"]
            text_format: dict[str, Any] = {
                "type": "json_schema",
                "name": spec["name"],
                "schema": spec["schema"],
                "strict": True,
            }
            if "description" in spec:
                text_format["description"] = spec["description"]
            body["text"] = {"format": text_format}
        async with open_stream(
            self._client, f"{self._base}/v1/responses", {"Authorization": f"Bearer {key}"}, body
        ) as frames:
            async for frame in frames:
                try:
                    e = json.loads(frame.data)
                except ValueError:
                    raise ProviderError(False, False, "invalid_upstream_event") from None
                if not isinstance(e, dict):
                    raise ProviderError(False, False, "invalid_upstream_event")
                kind = e.get("type")
                if kind == "response.output_text.delta":
                    yield Delta(delta_text(e.get("delta")))
                elif kind in ("response.completed", "response.incomplete"):
                    response = e.get("response")
                    response = as_dict(response)
                    usage = response.get("usage")
                    if not isinstance(usage, dict):
                        raise ProviderError(False, False, "usage_unknown")
                    meters = _normalize(usage)  # raises invalid_usage for a missing or malformed counter
                    if meters is None:
                        raise ProviderError(False, False, "invalid_usage")
                    yield Usage(meters, response.get("id") if isinstance(response.get("id"), str) else None)
                    yield Done("partial" if kind == "response.incomplete" else "succeeded")
                    return
                elif kind in ("error", "response.failed"):
                    raise ProviderError(False, False, "upstream_incomplete")
        raise ProviderError(False, False, "stream_interrupted")


def _normalize(usage: Mapping[str, Any]) -> dict[str, Any] | None:
    """OpenAI counts cached and cache-write tokens inside input."""
    details = as_dict(usage.get("input_tokens_details"))
    cached, written = counter(details, "cached_tokens") or 0, counter(details, "cache_write_tokens") or 0
    return valid_meters(
        {
            "input": (counter(usage, "input_tokens", True) or 0) - cached - written,
            "cached": cached,
            "cache_write": written,
            "output": counter(usage, "output_tokens", True),
        }
    )
