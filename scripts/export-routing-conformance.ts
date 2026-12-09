// Writes conformance/routing.v1.json: language-neutral cases generated from the TypeScript
// reference `route` (hard limits first, then weighted scoring, ordered by score then id).
// Go and Python must reproduce every case: same candidates in the same order, same exclusion
// reasons, same costs (decimal strings) and the same scores (IEEE doubles, compared exactly).
// tests/conformance.test.ts fails if this file drifts from the TypeScript behaviour.
//
// Offering ids use [a-z0-9] only, so the id tie-break (localeCompare in TypeScript) is the same
// as a byte-wise comparison in every other language.
import { writeFileSync } from "node:fs";
import { route } from "@supersolutions/super-router-core";
import { RouterError } from "@supersolutions/super-router-contracts";

let seed = 20261108;
const rand = (n: number) => {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed % n;
};
const pick = <T>(items: T[]) => items[rand(items.length)]!;
const big = (digits: number) => {
  let s = String(1 + rand(9));
  for (let i = 1; i < digits; i++) s += String(rand(10));
  return s;
};
const chance = (n: number) => rand(n) === 0;

const kinds = ["image", "video", "audio", "task"] as const;
const meterOf = {
  image: "images",
  video: "video_ms",
  audio: "audio_ms",
  task: "tasks",
} as const;
const meters = ["images", "video_ms", "audio_ms", "tasks"] as const;
const regions = ["us", "eu", "tw", "jp"];
const labels = ["fast", "safe", "cheap", "eu-only", "beta"];
const models = ["m1", "m2", "m3"];

function price(kind: (typeof kinds)[number] | undefined, full: boolean) {
  const p: Record<string, unknown> = {
    asset: "credits",
    input: pick(["0", "1", big(1 + rand(6))]),
    cached: pick(["0", "1", big(1 + rand(5))]),
    cache_write: pick(["0", big(1 + rand(5))]),
    output: pick(["0", "1", big(1 + rand(7))]),
    per: pick([1, 1000, 1_000_000]),
  };
  if (kind) {
    const m: Record<string, unknown> = {};
    for (const k of meters)
      if (k === meterOf[kind] ? !chance(12) : full && chance(3))
        m[k] = {
          atoms: pick(["0", "1", big(1 + rand(7))]),
          per: pick([1, 1000, 1_000_000]),
        };
    if (Object.keys(m).length) p.media = m;
  }
  return p;
}
function maxUsage(only: string | undefined, extras: boolean) {
  const u: Record<string, number> = {};
  for (const k of meters)
    if (k === only ? !chance(10) : extras && chance(4))
      u[k] = pick([0, 1, 5, 1000, 123456]);
  return u;
}

function offering(
  id: string,
  kind: (typeof kinds)[number] | undefined,
  svc: { regions: string[]; model: string },
  loose: boolean,
  tame: boolean,
) {
  const o: Record<string, unknown> = {
    id,
    provider: pick(["p1", "p2"]),
    model: loose ? pick(models) : svc.model,
    upstream_model: "u-" + id,
    region: loose ? pick(regions) : pick(svc.regions),
    labels: tame ? [...labels] : labels.filter(() => chance(2)),
    enabled: tame ? !chance(10) : !chance(8),
    source: pick(["platform", "byok"]),
    max_input_tokens: pick([100, 4096, 128000, 1000000]),
    max_output_tokens: tame ? 8192 : pick([64, 1024, 4096, 8192]),
    price: price(kind, true),
  };
  if (kind) {
    o.task_kind = kind;
    if (!chance(15)) o.max_usage = maxUsage(meterOf[kind], true);
  }
  if (!chance(4)) o.latency_ms = pick([0, 50, 400, 2500, 90000]);
  if (!chance(4)) o.reliability = pick([0, 0.5, 0.999, 1, rand(1000) / 1000]);
  if (!chance(4)) o.quality = pick([0, 0.25, 1, rand(1000) / 1000]);
  return o;
}

function weights() {
  const w = [rand(10), rand(10), rand(10), rand(10)];
  if (!w.some(Boolean)) w[0] = 1;
  const s = w.reduce((a, b) => a + b, 0);
  return {
    cost: w[0]! / s,
    latency: w[1]! / s,
    reliability: w[2]! / s,
    quality: w[3]! / s,
  };
}

function run(fn: () => unknown): { ok: unknown } | { error: string } {
  try {
    return { ok: fn() };
  } catch (e) {
    if (e instanceof RouterError) return { error: e.code };
    throw e;
  }
}
const view = (r: ReturnType<typeof route>) => ({
  candidates: r.candidates.map((c) => ({
    id: c.offering.id,
    cost: c.cost.toString(),
    score: c.score,
  })),
  excluded: r.excluded,
});

const efforts = ["minimal", "low", "medium", "high", "xhigh"] as const;
const wires = [
  "openai.reasoning.effort",
  "anthropic.output_config.effort",
  "openai_chat.reasoning_effort",
  "gemini.thinking_level",
];
function reasoning() {
  const levels = efforts.filter(() => chance(2));
  if (!levels.length) levels.push(pick([...efforts]));
  const r: Record<string, unknown> = { levels, wire: pick(wires) };
  if (chance(2)) r.default = pick(levels);
  return r;
}

const cases: {
  service: unknown;
  invocation: unknown;
  expect: ReturnType<typeof run>;
}[] = [];
function generate(n: number) {
  const kind = n % 3 === 0 ? undefined : pick([...kinds]);
  const tame = !chance(3);
  const loose = !tame && chance(2);
  const svcRegions = regions.filter(() => chance(2));
  if (!svcRegions.length) svcRegions.push(pick(regions));
  const model = pick(models);
  const mode = pick(["specific", "pool", "tier"] as const);
  const count = 1 + rand(8);
  const ids = new Set<string>();
  while (ids.size < count) ids.add(pick(["a", "b", "c", "x", "m"]) + rand(40));
  const svc: Record<string, unknown> = {
    id: "svc" + n,
    version: 1,
    mode,
    offerings: [...ids].map((id) =>
      // a task service sometimes lists an offering of another kind or a plain text one
      offering(
        id,
        kind && (tame || !chance(6))
          ? kind
          : chance(6)
            ? pick([...kinds])
            : kind,
        { regions: svcRegions, model },
        loose,
        tame,
      ),
    ),
    regions: svcRegions,
    required_labels: tame ? [] : labels.filter(() => chance(6)),
    price: price(undefined, false),
    max_attempts: 2,
    max_output_tokens: 4096,
    max_provider_cost: tame
      ? pick([big(15), big(25), "1" + "0".repeat(29)])
      : pick(["0", "50", big(1 + rand(4)), big(12), big(25)]),
    weights: weights(),
    cost_scale: pick(["1", "7", "1000", big(1 + rand(12)), big(20)]),
    latency_scale_ms: pick([1, 1000, 5000.5, 100000]),
    unknown_score: pick([0, 0.5, 1, rand(1000) / 1000]),
  };
  if (mode === "specific") svc.model = model;
  if (mode === "tier") svc.tier = "pro";
  if (kind && (tame || !chance(10))) svc.task_kind = kind;
  const invocation: Record<string, unknown> = {
    input: kind
      ? { messages: [], task: { kind, prompt: "p" } }
      : { messages: [{ role: "user", content: "hi" }] },
    limits: {
      max_output_tokens: tame ? pick([1, 64]) : pick([1, 64, 1024, 4096, 8192]),
      timeout_ms: 30000,
    },
    stream: false,
  };
  if (kind)
    (invocation.limits as Record<string, unknown>).max_usage = chance(15)
      ? undefined
      : maxUsage(meterOf[kind], chance(tame ? 25 : 4));
  return { svc, invocation };
}
function push(svc: unknown, invocation: unknown) {
  const input = JSON.parse(JSON.stringify(invocation));
  const service = JSON.parse(JSON.stringify(svc));
  cases.push({
    service,
    invocation: input,
    expect: run(() => view(route(service as never, input as never))),
  });
}
for (let n = 0; n < 400; n++) {
  const { svc, invocation } = generate(n);
  push(svc, invocation);
}
// Reasoning effort: offerings carry a random reasoning capability (or none) and the invocation asks for a random
// effort (or none). An offering that otherwise passes the hard limits is excluded with `reasoning_unsupported` when it
// has no capability or its levels lack the effort; with no `reasoning` in the invocation nothing changes.
for (let n = 400; n < 480; n++) {
  const { svc, invocation } = generate(n);
  for (const o of svc.offerings as Record<string, unknown>[])
    if (!chance(4)) o.reasoning = reasoning();
  if (!chance(5)) invocation.reasoning = { effort: pick([...efforts]) };
  push(svc, invocation);
}
// Hand-written reasoning cases with fixed outcomes.
{
  const offer = (id: string, r?: Record<string, unknown>) => ({
    id,
    provider: "p1",
    model: "m1",
    upstream_model: "u-" + id,
    region: "us",
    labels: [],
    enabled: true,
    source: "platform",
    max_input_tokens: 4096,
    max_output_tokens: 8192,
    price: {
      asset: "credits",
      input: "1",
      cached: "0",
      cache_write: "0",
      output: "1",
      per: 1,
    },
    ...(r ? { reasoning: r } : {}),
  });
  const fixed = (offerings: unknown[]) => ({
    id: "svcreasoning",
    version: 1,
    mode: "pool",
    offerings,
    regions: ["us"],
    required_labels: [],
    price: price(undefined, false),
    max_attempts: 2,
    max_output_tokens: 4096,
    max_provider_cost: "1000000",
    weights: { cost: 1, latency: 0, reliability: 0, quality: 0 },
    cost_scale: "100000",
    latency_scale_ms: 1000,
    unknown_score: 0.5,
  });
  const chat = (effort?: string) => ({
    input: { messages: [{ role: "user", content: "hi" }] },
    limits: { max_output_tokens: 64, timeout_ms: 30000 },
    stream: false,
    ...(effort ? { reasoning: { effort } } : {}),
  });
  const pool = [
    offer("r1", {
      levels: ["low", "medium", "high"],
      default: "medium",
      wire: "openai.reasoning.effort",
    }),
    offer("r2", {
      levels: ["low", "medium", "high", "xhigh"],
      wire: "anthropic.output_config.effort",
    }),
    offer("r3"),
    offer("r4", { levels: ["minimal"], wire: "gemini.thinking_level" }),
  ];
  push(fixed(pool), chat("high")); // r1, r2 stay; r3 (no capability) and r4 (levels lack it) are excluded
  push(fixed(pool), chat("xhigh")); // only r2
  push(fixed(pool), chat("minimal")); // only r4
  push(fixed(pool), chat()); // absent: every offering routes, capability or not
  push(fixed([pool[0], pool[2]]), chat("xhigh")); // none left: the router answers 422 unsupported_capability
  push(fixed([{ ...pool[1], region: "eu" }, pool[0]]), chat("xhigh")); // an earlier hard limit wins
  // Thinking's sampling limits: the Anthropic adapter turns adaptive thinking on with every effort, and thinking
  // refuses `temperature` and accepts `top_p` only from 0.95 to 1. An offering on that wire is excluded with
  // `reasoning_sampling_conflict` (after `reasoning_unsupported`); other wires, and requests without an effort, are not.
  const sampled = (effort: string | undefined, sampling: object) => ({
    ...chat(effort),
    sampling,
  });
  push(fixed(pool), sampled("high", { temperature: 0.2 })); // r2 excluded, r1 serves
  push(fixed(pool), sampled("high", { temperature: 0 })); // any temperature, even 0
  push(fixed(pool), sampled("high", { top_p: 0.5 })); // top_p below 0.95
  push(fixed(pool), sampled("high", { top_p: 0.95 })); // the lower bound is allowed
  push(fixed(pool), sampled("high", { top_p: 1 })); // and so is 1
  push(fixed(pool), sampled("high", { stop: ["END"] })); // stop is not restricted
  push(fixed(pool), sampled(undefined, { temperature: 0.2 })); // no effort: no thinking, nothing excluded
  push(fixed(pool), sampled("xhigh", { temperature: 0.2 })); // only r2 had xhigh: none left, 422
  push(fixed(pool), sampled("minimal", { temperature: 0.2 })); // r4 is on the Gemini wire: not restricted
  push(fixed([pool[1]]), sampled("low", { temperature: 1.5, top_p: 0.5 })); // none left: 422 naming temperature
  push(fixed([pool[1]]), sampled("medium", { top_p: 0.94 })); // none left: 422 naming top_p
  push(fixed([pool[1]]), sampled("minimal", { temperature: 1 })); // a level it lacks wins over sampling
  // `rejects`: sampling controls an offering refuses outright, with or without an effort. An offering is excluded
  // with `parameter_rejected` (after `reasoning_unsupported`, before `reasoning_sampling_conflict`) when the call sets
  // one of them; a control it does not list is not restricted.
  const refusing = (
    id: string,
    rejects: string[],
    r?: Record<string, unknown>,
  ) => ({ ...offer(id, r), rejects });
  const plain = [refusing("p1", ["temperature"]), offer("p2")];
  push(fixed(plain), sampled(undefined, { temperature: 0.2 })); // p1 excluded, p2 serves
  push(fixed(plain), sampled(undefined, { top_p: 0.5 })); // top_p is not in p1's list
  push(fixed(plain), sampled(undefined, { stop: ["END"] })); // nor is stop
  push(fixed(plain), chat()); // no sampling: nothing excluded
  push(fixed([refusing("p3", ["top_p"])]), sampled(undefined, { top_p: 1 })); // any value: none left, 422
  push(
    fixed([refusing("p4", ["top_p", "temperature"]), plain[0]]),
    sampled(undefined, { temperature: 1, top_p: 0.5 }),
  ); // both excluded: none left, 422 naming the first listed control the call sets
  push(fixed([refusing("p5", [])]), sampled(undefined, { temperature: 1 })); // an empty list refuses nothing
  const thinker = (id: string, rejects: string[]) =>
    refusing(id, rejects, {
      levels: ["low", "high"],
      wire: "anthropic.output_config.effort",
    });
  push(
    fixed([thinker("t1", ["temperature"]), thinker("t2", []), pool[0]]),
    sampled("high", { temperature: 0.2 }),
  ); // t1 parameter_rejected, t2 reasoning_sampling_conflict, r1 serves
  push(
    fixed([thinker("t1", ["top_p"]), thinker("t2", ["temperature"])]),
    sampled("high", { temperature: 0.2 }),
  ); // t1 conflicts under thinking, t2 refuses temperature: none left, 422 unsupported_parameter
  push(
    fixed([
      refusing("p6", ["temperature"], {
        levels: ["low", "medium", "high"],
        wire: "openai.reasoning.effort",
      }),
      pool[1],
    ]),
    sampled("xhigh", { temperature: 0.2 }),
  ); // p6 lacks xhigh (reasoning_unsupported wins), r2 conflicts: none left
  push(
    fixed([{ ...refusing("p7", ["temperature"]), region: "eu" }]),
    sampled(undefined, { temperature: 0.2 }),
  ); // an earlier hard limit wins
  // Thinking refuses a forced tool choice (`required` or a named tool; `auto` and `none` are fine). An offering on the
  // Anthropic wire is excluded with `reasoning_tool_choice_conflict` (after `reasoning_sampling_conflict`); other wires,
  // and requests without an effort, are not.
  const forced = (effort: string | undefined, tool_choice: unknown) => {
    const c = chat(effort);
    return {
      ...c,
      input: {
        ...c.input,
        tools: [{ name: "get", input_schema: { type: "object" } }],
        tool_choice,
      },
    };
  };
  push(fixed(pool), forced("high", "required")); // r2 excluded, r1 serves
  push(fixed(pool), forced("high", { name: "get" })); // a named tool is forced too
  push(fixed(pool), forced("high", "auto")); // auto is allowed
  push(fixed(pool), forced("high", "none")); // none is allowed
  push(fixed(pool), forced(undefined, "required")); // no effort: no thinking, nothing excluded
  push(fixed(pool), forced("xhigh", "required")); // only r2 had xhigh: none left, 422
  push(fixed(pool), forced("minimal", { name: "get" })); // r4 is on the Gemini wire: not restricted
  push(fixed([pool[1]]), forced("low", "required")); // none left: 422 naming the forced tool choice
  push(fixed([pool[1]]), forced("minimal", "required")); // a level it lacks wins over tool choice
  push(fixed([pool[1]]), {
    ...forced("low", { name: "get" }),
    sampling: { temperature: 0.2 },
  }); // sampling comes first: r2 reasoning_sampling_conflict
  push(
    fixed([thinker("t1", ["temperature"]), thinker("t2", [])]),
    forced("high", "required"),
  ); // t1 and t2 both conflict on tool choice (no sampling set): none left, 422
}

const out = {
  version: 1,
  note: "Generated by scripts/export-routing-conformance.ts from the TypeScript reference. Costs are decimal strings; scores are IEEE doubles and must match exactly.",
  route: cases,
};
writeFileSync(
  new URL("../conformance/routing.v1.json", import.meta.url),
  '{\n "version": 1,\n "note": ' +
    JSON.stringify(out.note) +
    ',\n "route": [\n' +
    cases.map((c) => "  " + JSON.stringify(c)).join(",\n") +
    "\n ]\n}\n",
);
const withCandidates = cases.filter(
  (c) =>
    "ok" in c.expect &&
    (c.expect.ok as { candidates: unknown[] }).candidates.length,
).length;
const reasons = new Set<string>();
for (const c of cases)
  if ("ok" in c.expect)
    for (const e of (c.expect.ok as { excluded: { reason: string }[] })
      .excluded)
      reasons.add(e.reason);
const errors = cases.filter((c) => "error" in c.expect).length;
console.log(
  `route ${cases.length}: ${withCandidates} with candidates, ${errors} error cases; reasons ${[...reasons].sort().join(",")}`,
);
