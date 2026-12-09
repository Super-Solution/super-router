// Reasoning effort: the router decides which offerings accept an effort (data on the offering), the adapters only
// write it where `offering.reasoning.wire` says, and nothing is sent when the invocation does not ask for it.
import test from "node:test";
import assert from "node:assert/strict";
import { Router, MockProvider } from "@supersolutions/super-router-core";
import { MemoryStore } from "@supersolutions/super-router-storage-memory";
import { OpenAIProvider } from "@supersolutions/super-router-provider-openai";
import { AnthropicProvider } from "@supersolutions/super-router-provider-anthropic";
import { createRouterHandler } from "@supersolutions/super-router-server";
import {
  Invocation,
  Service,
  RouterError,
  type Offering,
} from "@supersolutions/super-router-contracts";
import {
  demoInput,
  demoService,
  principal,
  digestKey,
} from "../scripts/demo-config.js";

const base = demoService.offerings[0]!;
const openaiOffering: Offering = {
  ...base,
  reasoning: {
    levels: ["low", "medium", "high"],
    default: "medium",
    wire: "openai.reasoning.effort",
  },
};
const anthropicOffering: Offering = {
  ...base,
  reasoning: {
    levels: ["low", "medium", "high", "xhigh"],
    wire: "anthropic.output_config.effort",
  },
};
const withEffort = (effort: string) =>
  Invocation.parse({ ...demoInput, reasoning: { effort } });

function capture() {
  const seen: { url: string; body: any }[] = [];
  const transport: typeof fetch = async (url, init) => {
    seen.push({ url: String(url), body: JSON.parse(init!.body as string) });
    return new Response("", { status: 400 });
  };
  return { seen, transport };
}
async function drain(it: AsyncIterable<unknown>) {
  try {
    for await (const _ of it);
  } catch (e) {
    return e;
  }
}

test("OpenAI writes reasoning.effort only when the invocation asks for it", async () => {
  const { seen, transport } = capture();
  const p = new OpenAIProvider(() => "k", transport);
  await drain(
    p.invoke(withEffort("high"), openaiOffering, new AbortController().signal),
  );
  assert.deepEqual(seen[0]!.body.reasoning, { effort: "high" });
  await drain(
    p.invoke(demoInput, openaiOffering, new AbortController().signal),
  );
  assert.equal("reasoning" in seen[1]!.body, false);
});

test("Anthropic writes adaptive thinking and output_config.effort, never budget_tokens", async () => {
  const { seen, transport } = capture();
  const p = new AnthropicProvider(() => "k", transport);
  await drain(
    p.invoke(
      withEffort("xhigh"),
      anthropicOffering,
      new AbortController().signal,
    ),
  );
  assert.deepEqual(seen[0]!.body.thinking, { type: "adaptive" });
  assert.deepEqual(seen[0]!.body.output_config, { effort: "xhigh" });
  assert.equal(JSON.stringify(seen[0]!.body).includes("budget_tokens"), false);
  await drain(
    p.invoke(demoInput, anthropicOffering, new AbortController().signal),
  );
  assert.equal("thinking" in seen[1]!.body, false);
  assert.equal("output_config" in seen[1]!.body, false);
});

test("an adapter refuses a wire it does not serve without calling upstream", async () => {
  const { seen, transport } = capture();
  const e: any = await drain(
    new OpenAIProvider(() => "k", transport).invoke(
      withEffort("low"),
      anthropicOffering,
      new AbortController().signal,
    ),
  );
  assert.equal(e.code, "unsupported_capability");
  assert.equal(e.definitive, true);
  const f: any = await drain(
    new AnthropicProvider(() => "k", transport).invoke(
      withEffort("low"),
      { ...base },
      new AbortController().signal,
    ),
  );
  assert.equal(f.code, "unsupported_capability");
  assert.equal(seen.length, 0);
});

async function routerWith(
  offerings: Offering[],
  providers: Record<string, any>,
) {
  const store = new MemoryStore();
  const service = Service.parse({ ...demoService, offerings });
  await store.publish(principal, service);
  await store.grant(
    principal,
    "customer_sale",
    service.price.asset,
    "100000",
    "g1",
  );
  return { store, router: new Router(store, providers, digestKey) };
}

test("an effort no offering accepts is 422 unsupported_capability naming the effort", async () => {
  const mock = new MockProvider();
  const { router } = await routerWith(
    [{ ...openaiOffering, provider: "mock" }],
    { mock },
  );
  await assert.rejects(
    router.infer(principal, withEffort("xhigh"), "k1"),
    (e) =>
      e instanceof RouterError &&
      e.code === "unsupported_capability" &&
      e.status === 422 &&
      /"xhigh"/.test(e.explanation ?? ""),
  );
  assert.equal(mock.calls, 0);
  const ok = await router.infer(principal, withEffort("medium"), "k2");
  assert.equal(ok.execution_status, "succeeded");
});

test("a wire the chosen provider does not serve is 422 before any reservation", async () => {
  const { seen, transport } = capture();
  const { router, store } = await routerWith(
    [{ ...anthropicOffering, provider: "openai" }],
    { openai: new OpenAIProvider(() => "k", transport) },
  );
  await assert.rejects(
    router.infer(principal, withEffort("high"), "k1"),
    (e) =>
      e instanceof RouterError &&
      e.code === "unsupported_capability" &&
      e.status === 422,
  );
  assert.equal(seen.length, 0);
  const [leg] = await store.balance(principal);
  assert.equal(leg!.held, "0");
});

test("HTTP: the 422 carries a message, and /v1/services lists the shared levels", async () => {
  const { router, store } = await routerWith(
    [
      { ...openaiOffering, id: "a", provider: "mock" },
      { ...anthropicOffering, id: "b", provider: "mock" },
      { ...base, id: "c", provider: "mock", enabled: false },
    ],
    { mock: new MockProvider() },
  );
  const handler = createRouterHandler({
    router,
    store,
    keys: [{ key: "sk_test_reasoning", principal }],
  });
  const headers = {
    authorization: "Bearer sk_test_reasoning",
    "content-type": "application/json",
  };
  const list = await handler(new Request("http://x/v1/services", { headers }));
  const body = (await list.json()) as any;
  assert.deepEqual(body.data[0].reasoning, {
    levels: ["low", "medium", "high"],
  });
  const refused = await handler(
    new Request("http://x/v1/inferences", {
      method: "POST",
      headers: { ...headers, "idempotency-key": "r1" },
      body: JSON.stringify({ ...demoInput, reasoning: { effort: "minimal" } }),
    }),
  );
  assert.equal(refused.status, 422);
  const err = ((await refused.json()) as any).error;
  assert.equal(err.code, "unsupported_capability");
  assert.match(err.message, /"minimal"/);
  const unknown = await handler(
    new Request("http://x/v1/inferences", {
      method: "POST",
      headers: { ...headers, "idempotency-key": "r2" },
      body: JSON.stringify({ ...demoInput, reasoning: { effort: "max" } }),
    }),
  );
  assert.equal(unknown.status, 400);
});

test("/v1/services omits reasoning when an enabled offering has none", async () => {
  const { router, store } = await routerWith(
    [
      { ...openaiOffering, id: "a", provider: "mock" },
      { ...base, id: "b", provider: "mock" },
    ],
    { mock: new MockProvider() },
  );
  const handler = createRouterHandler({
    router,
    store,
    keys: [{ key: "sk_test_reasoning", principal }],
  });
  const list = await handler(
    new Request("http://x/v1/services", {
      headers: { authorization: "Bearer sk_test_reasoning" },
    }),
  );
  assert.equal("reasoning" in ((await list.json()) as any).data[0], false);
});

test("Anthropic puts structured output and the effort in one output_config, next to the cache switch", async () => {
  const { seen, transport } = capture();
  const p = new AnthropicProvider(() => "k", transport);
  const schema = {
    type: "object",
    properties: { a: { type: "string" } },
    required: ["a"],
    additionalProperties: false,
  };
  await drain(
    p.invoke(
      Invocation.parse({
        ...demoInput,
        reasoning: { effort: "high" },
        cache: { mode: "auto" },
        response_format: {
          type: "json_schema",
          json_schema: { name: "answer", schema },
        },
      }),
      anthropicOffering,
      new AbortController().signal,
    ),
  );
  assert.deepEqual(seen[0]!.body.output_config, {
    format: { type: "json_schema", schema },
    effort: "high",
  });
  assert.deepEqual(seen[0]!.body.thinking, { type: "adaptive" });
  assert.deepEqual(seen[0]!.body.cache_control, { type: "ephemeral" });
});

test("reasoning and reasoning_effort are exclusive; reasoning_effort alone still reaches OpenAI", async () => {
  assert.equal(
    Invocation.safeParse({
      ...demoInput,
      reasoning: { effort: "high" },
      reasoning_effort: "high",
    }).success,
    false,
  );
  assert.equal(
    Invocation.safeParse({ ...demoInput, reasoning_effort: "xhigh" }).success,
    false,
  );
  const { seen, transport } = capture();
  await drain(
    new OpenAIProvider(() => "k", transport).invoke(
      Invocation.parse({ ...demoInput, reasoning_effort: "low" }),
      { ...base },
      new AbortController().signal,
    ),
  );
  assert.deepEqual(seen[0]!.body.reasoning, { effort: "low" });
});

/** A mock that carries the sampling controls, so the capability filter lets temperature and top_p through. */
class SamplingMock extends MockProvider {
  capabilities = { temperature: true, top_p: true };
}

test("thinking's sampling limits exclude the Anthropic-wire offering, and another offering still serves", async () => {
  const anthropic = new SamplingMock();
  const openai = new SamplingMock();
  const { router } = await routerWith(
    [
      { ...anthropicOffering, id: "a", provider: "anthropic" },
      {
        ...openaiOffering,
        id: "o",
        provider: "openai",
        price: { ...base.price, input: "9", output: "9" },
      },
    ],
    { anthropic, openai },
  );
  const hot = Invocation.parse({
    ...demoInput,
    reasoning: { effort: "high" },
    sampling: { temperature: 0.2 },
  });
  const ok = await router.infer(principal, hot, "k1");
  assert.equal(ok.execution_status, "succeeded");
  assert.equal(anthropic.calls, 0);
  assert.equal(openai.calls, 1);
  // top_p from 0.95 to 1 is allowed with thinking, and the cheaper Anthropic offering is chosen again.
  const fine = Invocation.parse({
    ...demoInput,
    reasoning: { effort: "high" },
    sampling: { top_p: 0.95 },
  });
  await router.infer(principal, fine, "k2");
  assert.equal(anthropic.calls, 1);
  // Without an effort the adapter sends no thinking, so temperature is not restricted.
  await router.infer(
    principal,
    Invocation.parse({ ...demoInput, sampling: { temperature: 0.2 } }),
    "k3",
  );
  assert.equal(anthropic.calls, 2);
});

test("no offering left for thinking's sampling limits is 422 unsupported_capability naming the parameter", async () => {
  const anthropic = new SamplingMock();
  const { router, store } = await routerWith(
    [{ ...anthropicOffering, id: "a", provider: "anthropic" }],
    { anthropic },
  );
  for (const [sampling, name] of [
    [{ temperature: 1 }, /"temperature"/],
    [{ top_p: 0.9 }, /"top_p" below 0\.95/],
  ] as const)
    await assert.rejects(
      router.infer(
        principal,
        Invocation.parse({
          ...demoInput,
          reasoning: { effort: "low" },
          sampling,
        }),
        "k-" + Object.keys(sampling)[0],
      ),
      (e) =>
        e instanceof RouterError &&
        e.code === "unsupported_capability" &&
        e.status === 422 &&
        name.test(e.explanation ?? "") &&
        /"low"/.test(e.explanation ?? ""),
    );
  assert.equal(anthropic.calls, 0);
  const [leg] = await store.balance(principal);
  assert.equal(leg!.held, "0");
});

test("rejects: an offering that refuses a sampling control is skipped, with or without an effort", async () => {
  const strict = new SamplingMock();
  const loose = new SamplingMock();
  const { router } = await routerWith(
    [
      {
        ...openaiOffering,
        id: "a",
        provider: "strict",
        rejects: ["temperature"],
      },
      {
        ...openaiOffering,
        id: "b",
        provider: "loose",
        price: { ...base.price, input: "9", output: "9" },
      },
    ],
    { strict, loose },
  );
  const call = (key: string, extra: object) =>
    router.infer(principal, Invocation.parse({ ...demoInput, ...extra }), key);
  await call("k1", { sampling: { temperature: 0.2 } });
  await call("k2", {
    reasoning: { effort: "high" },
    sampling: { temperature: 0.2 },
  });
  assert.equal(loose.calls, 2);
  // A control the offering does not list is not restricted, and the cheaper offering is chosen again.
  await call("k3", { sampling: { top_p: 0.5 } });
  await call("k4", {});
  assert.equal(strict.calls, 2);
});

test("rejects: nothing left is 422 unsupported_parameter naming the control, ahead of unsupported_capability", async () => {
  const mock = new SamplingMock();
  const { router, store } = await routerWith(
    [
      {
        ...anthropicOffering,
        id: "a",
        provider: "m",
        rejects: ["top_p", "temperature"],
      },
      { ...anthropicOffering, id: "b", provider: "m" },
    ],
    { m: mock },
  );
  const refused = async (key: string, extra: object) => {
    try {
      await router.infer(
        principal,
        Invocation.parse({ ...demoInput, ...extra }),
        key,
      );
    } catch (e) {
      return e as RouterError;
    }
    assert.fail("served");
  };
  // a refuses both controls (top_p is listed first, so it is named), b conflicts with thinking: the refused
  // control wins over the thinking conflict.
  const e = await refused("k1", {
    reasoning: { effort: "high" },
    sampling: { temperature: 1, top_p: 0.5 },
  });
  assert.equal(e.code, "unsupported_parameter");
  assert.equal(e.status, 422);
  assert.deepEqual(e.details, { parameter: "top_p" });
  assert.match(e.explanation ?? "", /"top_p"/);
  assert.equal(mock.calls, 0);
  // top_p 0.96 is allowed under thinking: a refuses it outright, b serves.
  const ok = await router.infer(
    principal,
    Invocation.parse({
      ...demoInput,
      reasoning: { effort: "low" },
      sampling: { top_p: 0.96 },
    }),
    "k2",
  );
  assert.equal(ok.execution_status, "succeeded");
  assert.equal(mock.calls, 1);
  const [leg] = await store.balance(principal);
  assert.equal(leg!.held, "0");
});

/** A mock that carries tools, so a forced tool choice reaches the routing filter instead of the capability refusal. */
class ToolsMock extends MockProvider {
  capabilities = { tools: true };
}

const forcing = (effort: string | undefined, tool_choice: unknown) =>
  Invocation.parse({
    ...demoInput,
    ...(effort ? { reasoning: { effort } } : {}),
    input: {
      ...demoInput.input,
      tools: [{ name: "get", input_schema: { type: "object" } }],
      tool_choice,
    },
  });

test("a forced tool choice excludes the Anthropic-wire offering, and another offering still serves", async () => {
  const anthropic = new ToolsMock();
  const openai = new ToolsMock();
  const { router } = await routerWith(
    [
      { ...anthropicOffering, id: "a", provider: "anthropic" },
      {
        ...openaiOffering,
        id: "o",
        provider: "openai",
        price: { ...base.price, input: "9", output: "9" },
      },
    ],
    { anthropic, openai },
  );
  // Thinking refuses a forced tool choice: "required" and a named tool go to the other offering.
  await router.infer(principal, forcing("high", "required"), "k1");
  await router.infer(principal, forcing("high", { name: "get" }), "k2");
  assert.deepEqual([anthropic.calls, openai.calls], [0, 2]);
  // auto and none are allowed with thinking, and without an effort there is no thinking.
  await router.infer(principal, forcing("high", "auto"), "k3");
  await router.infer(principal, forcing("high", "none"), "k4");
  await router.infer(principal, forcing(undefined, "required"), "k5");
  assert.deepEqual([anthropic.calls, openai.calls], [3, 2]);
});

test("no offering left for a forced tool choice is 422 unsupported_capability naming the conflict", async () => {
  const anthropic = new ToolsMock();
  const { router, store } = await routerWith(
    [{ ...anthropicOffering, id: "a", provider: "anthropic" }],
    { anthropic },
  );
  for (const choice of ["required", { name: "get" }] as const)
    await assert.rejects(
      router.infer(
        principal,
        forcing("low", choice),
        "k-" + JSON.stringify(choice),
      ),
      (e) =>
        e instanceof RouterError &&
        e.code === "unsupported_capability" &&
        e.status === 422 &&
        /^a forced tool choice is not supported with reasoning effort "low"/.test(
          e.explanation ?? "",
        ),
    );
  assert.equal(anthropic.calls, 0);
  const [leg] = await store.balance(principal);
  assert.equal(leg!.held, "0");
});
