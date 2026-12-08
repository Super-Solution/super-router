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
