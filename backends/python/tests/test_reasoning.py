# SPDX-License-Identifier: Apache-2.0
"""Reasoning effort: the router decides which offerings accept an effort (data on the offering), the adapters only
write it where ``offering["reasoning"]["wire"]`` says, and nothing is sent when the invocation does not ask for it."""

import asyncio
import contextlib
import copy
import json

import httpx
import pytest
import uvicorn
from dataplane_runner import DATA, DIGEST_KEY

from super_router.contracts import Principal, ProviderError, parse_invocation, parse_service
from super_router.pricing import RouterError
from super_router.providers import AnthropicProvider, OpenAIProvider
from super_router.router import MockProvider, Router
from super_router.routing import route, thinking_tool_choice_message
from super_router.server import Key, StaticKeys, create_app
from super_router.stores.memory import MemoryStore

pytestmark = pytest.mark.anyio

OWNER = Principal("ws", "test", "c1", ("invoke", "service:write", "billing:write", "billing:read", "routing:write"))
OPENAI = {"levels": ["low", "medium", "high"], "default": "medium", "wire": "openai.reasoning.effort"}
ANTHROPIC = {"levels": ["low", "medium", "high", "xhigh"], "wire": "anthropic.output_config.effort"}


def invocation(effort=None):
    raw = copy.deepcopy(DATA["invocation"])
    if effort:
        raw["reasoning"] = {"effort": effort}
    return parse_invocation(raw)


def capture():
    seen: list[dict] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(json.loads(request.content))
        return httpx.Response(400)

    return seen, httpx.AsyncClient(transport=httpx.MockTransport(handler))


async def drain(provider, inv, offering):
    with pytest.raises(ProviderError) as e:
        async for _ in provider.invoke(inv, offering):
            pass
    return e.value


async def test_openai_writes_reasoning_effort_only_when_asked():
    seen, client = capture()
    p = OpenAIProvider("k", "http://upstream", client)
    offering = {"upstream_model": "m", "reasoning": OPENAI}
    await drain(p, invocation("high"), offering)
    await drain(p, invocation(), offering)
    assert seen[0]["reasoning"] == {"effort": "high"}
    assert "reasoning" not in seen[1]


async def test_anthropic_writes_adaptive_thinking_and_output_config_never_budget_tokens():
    seen, client = capture()
    p = AnthropicProvider("k", "http://upstream", client)
    offering = {"upstream_model": "m", "reasoning": ANTHROPIC}
    await drain(p, invocation("xhigh"), offering)
    await drain(p, invocation(), offering)
    assert seen[0]["thinking"] == {"type": "adaptive"}
    assert seen[0]["output_config"] == {"effort": "xhigh"}
    assert "budget_tokens" not in json.dumps(seen[0])
    assert "thinking" not in seen[1] and "output_config" not in seen[1]


async def test_anthropic_shares_output_config_with_structured_output_next_to_the_cache_switch():
    seen, client = capture()
    schema = {
        "type": "object",
        "properties": {"a": {"type": "string"}},
        "required": ["a"],
        "additionalProperties": False,
    }
    raw = copy.deepcopy(DATA["invocation"])
    raw["reasoning"] = {"effort": "high"}
    raw["cache"] = {"mode": "auto"}
    raw["response_format"] = {"type": "json_schema", "json_schema": {"name": "answer", "schema": schema}}
    await drain(
        AnthropicProvider("k", "http://upstream", client),
        parse_invocation(raw),
        {"upstream_model": "m", "reasoning": ANTHROPIC},
    )
    assert seen[0]["output_config"] == {"format": {"type": "json_schema", "schema": schema}, "effort": "high"}
    assert seen[0]["thinking"] == {"type": "adaptive"}
    assert seen[0]["cache_control"] == {"type": "ephemeral"}


def test_reasoning_and_reasoning_effort_are_exclusive():
    raw = copy.deepcopy(DATA["invocation"])
    raw["reasoning"] = {"effort": "high"}
    raw["reasoning_effort"] = "high"
    with pytest.raises(RouterError) as e:
        parse_invocation(raw)
    assert e.value.code == "invalid_request"


async def test_an_adapter_refuses_a_wire_it_does_not_serve_without_calling_upstream():
    seen, client = capture()
    e = await drain(
        OpenAIProvider("k", "http://upstream", client),
        invocation("low"),
        {"upstream_model": "m", "reasoning": ANTHROPIC},
    )
    assert (e.definitive, e.code) == (True, "unsupported_capability")
    f = await drain(AnthropicProvider("k", "http://upstream", client), invocation("low"), {"upstream_model": "m"})
    assert f.code == "unsupported_capability"
    assert seen == []


async def router_with(offerings, providers):
    store = MemoryStore()
    service = copy.deepcopy(DATA["services"]["chat"])
    service["offerings"] = offerings
    await store.publish(OWNER, parse_service(service), "self-host")
    await store.grant(OWNER, "customer_sale", "credit:demo", "100000", "g1")
    return store, Router(store, providers, DIGEST_KEY)


def offering(**extra):
    o = copy.deepcopy(DATA["services"]["chat"]["offerings"][0])
    o.update(extra)
    return o


async def test_an_effort_no_offering_accepts_is_422_naming_the_effort():
    mock = MockProvider()
    _, router = await router_with([offering(reasoning=OPENAI)], {"ok": mock})
    with pytest.raises(RouterError) as e:
        await router.infer(OWNER, invocation("xhigh"), "k1")
    assert (e.value.code, e.value.status) == ("unsupported_capability", 422)
    assert '"xhigh"' in (e.value.message or "")
    assert mock.calls == 0
    ok = await router.infer(OWNER, invocation("medium"), "k2")
    assert ok["execution_status"] == "succeeded"


async def test_a_wire_the_provider_does_not_serve_is_422_before_any_reservation():
    seen, client = capture()
    store, router = await router_with(
        [offering(reasoning=ANTHROPIC)], {"ok": OpenAIProvider("k", "http://upstream", client)}
    )
    with pytest.raises(RouterError) as e:
        await router.infer(OWNER, invocation("high"), "k1")
    assert (e.value.code, e.value.status) == ("unsupported_capability", 422)
    assert seen == []
    assert [leg.held for leg in await store.balance(OWNER)] == ["0"]


@pytest.fixture
async def serve():
    stack = contextlib.AsyncExitStack()

    async def setup(offerings) -> str:
        store, router = await router_with(offerings, {"ok": MockProvider()})
        app = create_app(router, store, StaticKeys([Key("owner-key", OWNER)]))
        server = uvicorn.Server(uvicorn.Config(app, host="127.0.0.1", port=0, log_level="warning", lifespan="on"))
        task = asyncio.create_task(server.serve())
        while not server.started:
            await asyncio.sleep(0.01)
        port = server.servers[0].sockets[0].getsockname()[1]

        async def stop() -> None:
            server.should_exit = True
            await task

        stack.push_async_callback(stop)
        return f"http://127.0.0.1:{port}"

    async with stack:
        yield setup


async def test_http_422_has_a_message_and_services_list_shared_levels(serve):
    url = await serve(
        [
            offering(id="a", reasoning=OPENAI),
            offering(id="b", reasoning=ANTHROPIC),
            offering(id="c", enabled=False),
        ]
    )
    headers = {"Authorization": "Bearer owner-key"}
    async with httpx.AsyncClient(base_url=url, timeout=10) as c:
        listed = (await c.get("/v1/services", headers=headers)).json()
        assert listed["data"][0]["reasoning"] == {"levels": ["low", "medium", "high"]}
        body = copy.deepcopy(DATA["invocation"])
        body["reasoning"] = {"effort": "minimal"}
        res = await c.post("/v1/inferences", headers={**headers, "Idempotency-Key": "r1"}, content=json.dumps(body))
        assert res.status_code == 422
        error = res.json()["error"]
        assert error["code"] == "unsupported_capability" and '"minimal"' in error["message"]
        body["reasoning"] = {"effort": "max"}
        res = await c.post("/v1/inferences", headers={**headers, "Idempotency-Key": "r2"}, content=json.dumps(body))
        assert (res.status_code, res.json()["error"]["code"]) == (400, "invalid_request")


async def test_services_omit_reasoning_when_an_enabled_offering_has_none(serve):
    url = await serve([offering(id="a", reasoning=OPENAI), offering(id="b")])
    async with httpx.AsyncClient(base_url=url, timeout=10) as c:
        listed = (await c.get("/v1/services", headers={"Authorization": "Bearer owner-key"})).json()
    assert "reasoning" not in listed["data"][0]


class SamplingMock(MockProvider):
    """A mock that carries the sampling controls, so the capability filter lets temperature and top_p through, and
    records which offering each call went to."""

    capabilities = frozenset({"temperature", "top_p"})

    def __init__(self) -> None:
        super().__init__()
        self.offerings: list[str] = []

    async def invoke(self, invocation, offering):
        self.offerings.append(offering["id"])
        async for event in super().invoke(invocation, offering):
            yield event


def sampled(effort, sampling):
    raw = copy.deepcopy(DATA["invocation"])
    if effort:
        raw["reasoning"] = {"effort": effort}
    raw["sampling"] = sampling
    return parse_invocation(raw)


async def test_thinking_sampling_limits_exclude_the_anthropic_wire_and_another_offering_serves():
    mock = SamplingMock()
    dear = offering(id="b", reasoning={"levels": ["high"], "wire": "openai.reasoning.effort"})
    dear["price"] = {**dear["price"], "input": "9", "output": "9"}
    _, router = await router_with([offering(id="a", reasoning=ANTHROPIC), dear], {"ok": mock})
    for key, inv in [
        ("k1", sampled("high", {"temperature": 0.2})),
        ("k2", sampled("high", {"top_p": 0.5})),
        ("k3", sampled("high", {"top_p": 0.95})),
        ("k4", sampled(None, {"temperature": 0.2})),
    ]:
        assert (await router.infer(OWNER, inv, key))["execution_status"] == "succeeded"
    assert mock.offerings == ["b", "b", "a", "a"]


async def test_thinking_sampling_limits_with_nothing_left_are_422_naming_the_parameter():
    mock = SamplingMock()
    store, router = await router_with([offering(reasoning=ANTHROPIC)], {"ok": mock})
    for key, inv, want in [
        (
            "k1",
            sampled("low", {"temperature": 1, "top_p": 0.5}),
            'sampling parameter "temperature" is not supported with reasoning effort "low"',
        ),
        (
            "k2",
            sampled("low", {"top_p": 0.94}),
            'sampling parameter "top_p" below 0.95 is not supported with reasoning effort "low"',
        ),
    ]:
        with pytest.raises(RouterError) as e:
            await router.infer(OWNER, inv, key)
        assert (e.value.code, e.value.status) == ("unsupported_capability", 422)
        assert (e.value.message or "").startswith(want)
    assert mock.offerings == []
    assert [leg.held for leg in await store.balance(OWNER)] == ["0"]


async def test_rejects_skip_an_offering_with_or_without_an_effort():
    mock = SamplingMock()
    dear = offering(id="b", reasoning={"levels": ["high"], "wire": "openai.reasoning.effort"})
    dear["price"] = {**dear["price"], "input": "9", "output": "9"}
    strict = offering(
        id="a", reasoning={"levels": ["high"], "wire": "openai.reasoning.effort"}, rejects=["temperature"]
    )
    _, router = await router_with([strict, dear], {"ok": mock})
    for key, inv in [
        ("k1", sampled(None, {"temperature": 0.2})),
        ("k2", sampled("high", {"temperature": 0.2})),
        ("k3", sampled(None, {"top_p": 0.5})),
        ("k4", invocation()),
    ]:
        assert (await router.infer(OWNER, inv, key))["execution_status"] == "succeeded"
    assert mock.offerings == ["b", "b", "a", "a"]


async def test_rejects_with_nothing_left_are_422_unsupported_parameter_ahead_of_capability():
    mock = SamplingMock()
    store, router = await router_with(
        [
            offering(id="a", reasoning=ANTHROPIC, rejects=["top_p", "temperature"]),
            offering(id="b", reasoning=ANTHROPIC),
        ],
        {"ok": mock},
    )
    # a refuses both controls (top_p is listed first, so it is named); b conflicts with thinking.
    with pytest.raises(RouterError) as e:
        await router.infer(OWNER, sampled("high", {"temperature": 1, "top_p": 0.5}), "k1")
    assert (e.value.code, e.value.status, e.value.details) == ("unsupported_parameter", 422, {"parameter": "top_p"})
    assert '"top_p"' in (e.value.message or "")
    assert mock.offerings == []
    # top_p 0.96 is allowed under thinking: a refuses it outright, b serves.
    assert (await router.infer(OWNER, sampled("high", {"top_p": 0.96}), "k2"))["execution_status"] == "succeeded"
    assert mock.offerings == ["b"]
    assert [leg.held for leg in await store.balance(OWNER)] == ["0"]


def forcing(effort, choice):
    """A request that forces a tool. This backend refuses tools at parsing (and the router parses again), so the choice
    is set on the parsed request and only `route` sees it: it must still agree with the other backends."""
    raw = copy.deepcopy(DATA["invocation"])
    if effort:
        raw["reasoning"] = {"effort": effort}
    inv = parse_invocation(raw)
    inv["input"]["tools"] = [{"name": "get", "input_schema": {"type": "object"}}]
    inv["input"]["tool_choice"] = choice
    return inv


def test_a_forced_tool_choice_excludes_the_anthropic_wire_and_another_offering_serves():
    dear = offering(id="b", reasoning={"levels": ["high"], "wire": "openai.reasoning.effort"})
    service = parse_service({**DATA["services"]["chat"], "offerings": [offering(id="a", reasoning=ANTHROPIC), dear]})
    for choice, effort, excluded in [
        ("required", "high", ["a"]),
        ({"name": "get"}, "high", ["a"]),
        ("auto", "high", []),
        ("none", "high", []),
        ("required", None, []),
    ]:
        _, out = route(service, forcing(effort, choice))
        assert [x["id"] for x in out if x["reason"] == "reasoning_tool_choice_conflict"] == excluded, (choice, effort)


def test_a_forced_tool_choice_message_names_the_effort():
    assert thinking_tool_choice_message(forcing("low", "required")) == (
        'a forced tool choice is not supported with reasoning effort "low" by any eligible offering of this service'
    )
