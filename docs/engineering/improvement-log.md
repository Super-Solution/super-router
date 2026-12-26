# Engineering improvement log

What was found and changed, what is still open, and what the three backends must keep in step. Read this before
starting a new round, and add to it instead of repeating work.

## Gate

`npm run check` (`scripts/check-all.sh [ts|go|python]`) runs everything against one PostgreSQL with database tests
required. Hosted CI is not used. Last full run, 2026-11-07: TypeScript 140 tests, Go `-race` all packages, Python 249 tests
(also on 3.10), ruff, mypy and gofmt clean.

## 2026-12-26: request limit per client address and a guard for typed provider addresses (Rust)

- **Rate limit.** `super-router-server` `limited` + `RateLimit` (GCRA, in process, at most 100 000 addresses, IPv6 per
  /64, client read behind a set number of trusted proxy hops). `super-router-server` binary:
  `SUPERROUTER_RATE_LIMIT_PER_MINUTE`, `SUPERROUTER_TRUSTED_PROXY_HOPS`. Off by default.
- **Provider addresses.** `super_router_contracts::net` (public address and host checks; `PublicDns` behind the
  `public-dns` feature) and `public_only()` on the three Rust providers.
- **Not in Go, Python or TypeScript yet.** No shared conformance data: neither is part of the data-plane contract.

## 2026-12-08: sampling controls an offering refuses (`rejects`)

Closes the per-model gap left below: newer Claude models refuse any non-default sampling, with or without thinking.
That stays data on the offering, as in Super Router Cloud (`backends/rust`, branch `feat/rust-reasoning-capabilities`),
whose names and semantics are matched: `rejects`, `valid_rejects`, `parameter_rejected`, `unsupported_parameter`.

- **Contract.** `Offering` gains optional `rejects`: request parameters the offering refuses, from Cloud's
  `SamplingParam` set (`temperature`, `top_p`, which is also all the OSS contract's `sampling` could refuse: `stop`
  and `seed` are provider capabilities). Unique; an empty list refuses nothing and is kept as sent; anything else
  (unknown or uppercase name, repeat, `null`, not an array) is 400 `invalid_request`. All four backends.
- **Routing.** An offering is excluded as `parameter_rejected` when the call sets one of its `rejects` (any value,
  with or without `reasoning`), right after `reasoning_unsupported`, as in Cloud (after the reasoning checks). The
  OSS-only, wire-keyed `reasoning_sampling_conflict` (thinking on the Anthropic wire, older models) stays and comes
  right after it: an offering whose data refuses the control is reported as refusing it, and the thinking rule only
  speaks for offerings whose data allows it.
- **422.** Nothing left with any `parameter_rejected` exclusion is 422 `unsupported_parameter` with
  `details: {"parameter": ...}` (Cloud's shape), naming the first listed control the call sets on the first such
  offering, plus a `message` (`sampling parameter "top_p" is not accepted by any eligible offering of this service`;
  Cloud sends no message, the OSS 422s all carry one). As in Cloud it wins over every `unsupported_capability`
  (here the thinking-sampling one, then the effort one). `unsupported_parameter` is added to the API_SPEC error table.
  Cloud lists `rejects` on its catalog endpoints, not on `/v1/services`, so `/v1/services` is unchanged.
- **Conformance.** `contracts.v1.json` +4 valid and +7 invalid service cases; `routing.v1.json` +11 hand-written
  cases (both from the export scripts, earlier cases unchanged; the Rust copies take them before their extras).
- **Gate (Windows host, local PostgreSQL 18 on 25433, database tests required).** TypeScript: typecheck, format,
  217 tests, none skipped (`docs/generated/openapi.json` regenerated). Go: gofmt, vet, all 11 packages with tests (422
  tests and subtests), without `-race`. Python: ruff, ruff format, mypy, 578 tests (811 subtests) with
  `PYTHONUTF8=1` and a selector event loop. Rust: `cargo fmt --check`, clippy with `-D warnings`, 270 tests.

## 2026-12-08: Gemini thinking level and thinking's sampling limits

Closes two gaps the entry below left open. All four backends, same conformance data.

- **Gemini `gemini.thinking_level`.** Only Rust and Go have a Gemini provider (TypeScript and Python have none, so
  nothing to do there). Both now serve the wire: the effort goes into `generationConfig.thinkingConfig.thinkingLevel`
  unchanged (no per-model mapping; the levels a model accepts are the offering's `reasoning.levels`), never with
  `thinkingBudget` (Google: sending both is a 400), merged into the same `generationConfig` as `maxOutputTokens`,
  structured output's `responseMimeType`/`responseJsonSchema` and the sampling fields. An effort on an offering with
  another wire (or none) is a definitive `unsupported_capability` before any call. Checked against
  <https://ai.google.dev/gemini-api/docs/thinking> (now served from aistudio.google.com; its generateContent REST
  example is `"generationConfig": {"thinkingConfig": {"thinkingLevel": "low"}}`, values lowercase) and
  <https://ai.google.dev/api/generate-content> (`GenerationConfig.thinkingConfig`, `ThinkingConfig.thinkingLevel`,
  enum `MINIMAL` to `XHIGH`). `provider-gemini.v1.json` +2 request cases with their own offering
  (`scripts/export-gemini-conformance.mjs`).
- **Anthropic sampling under thinking.** <https://platform.claude.com/docs/en/build-with-claude/thinking> ("Limits and
  feature compatibility", "Sampling parameters"): while thinking is on, `temperature` and `top_k` are incompatible
  with it and `top_p` is allowed only from 0.95 to 1 (the adaptive-thinking and effort pages add nothing to this;
  newer models refuse any non-default sampling regardless of thinking, and API version `2026-10-21` refuses all three
  on every model; the adapters send `2023-06-01`). The Anthropic adapter turns adaptive thinking on only with
  `reasoning`, so routing now excludes, only when the request has `reasoning`, an offering whose wire is
  `anthropic.output_config.effort` when the request sends `sampling.temperature` (any value) or `sampling.top_p` below
  0.95: `reasoning_sampling_conflict`, right after `reasoning_unsupported`. Keyed on the wire, never a model name, so
  an offering on another wire still serves the request. Nothing left with any such exclusion is 422
  `unsupported_capability` (the contract has no `unsupported_parameter`) whose `message` names the parameter and the
  effort (`temperature` first when both are sent); it takes precedence over the `reasoning_unsupported` message. The
  contract has no `top_k`. `routing.v1.json` +12 hand-written cases (the Rust copy takes them before its extras).
- **Forced tool choice with thinking (review follow-up).** The same adapter sends `thinking: {type: "adaptive"}` on
  every reasoning call, and Anthropic refuses thinking together with a forced tool choice (`tool_choice` `any` or a
  named tool; only `auto` and `none` are allowed;
  <https://platform.claude.com/docs/en/build-with-claude/extended-thinking>, "Feature compatibility"), which was an
  upstream 400 after dispatch. Routing now excludes an offering on the `anthropic.output_config.effort` wire with
  `reasoning_tool_choice_conflict` when the request has `reasoning` and `tool_choice` is `"required"` or a named tool,
  right after `reasoning_sampling_conflict`; wire-keyed, so another offering still serves. Nothing left is 422
  `unsupported_capability` naming the forced tool choice and the effort (after the sampling message, before
  `reasoning_unsupported`). `routing.v1.json` +11 cases, in the Rust copy as well; Python only has the routing rule
  (it refuses tools at parsing). The "unserved wire is refused even while the offering is cooling" rule (Go, Rust)
  has no shared case: the dataplane mock serves every wire, so it is a per-backend test (Go
  `server/reasoning_test.go`, Rust `server/tests/reasoning.rs`). `docs/generated/openapi.json` now describes the error
  body (`message`, `details.parameter`) and the `/v1/services` entry with `reasoning.levels`.
- **Still not covered.** (The per-model rule, newer Claude models refusing non-default sampling even without thinking,
  is now offering data: `rejects`, in the entry above.) Replaying an Anthropic tool-use
  turn with thinking on may need the earlier thinking blocks, which the router does not keep. Nothing was run against
  a live upstream.
- **Gate (Windows host, local PostgreSQL 18 on 25433, database tests required).** TypeScript: typecheck, format, 215
  tests, none skipped. Go: gofmt, vet, all 11 packages with tests (420 tests and subtests), without `-race`. Python:
  ruff, ruff format, mypy, 565 tests (800 subtests) with `PYTHONUTF8=1` and a selector event loop. Rust: `cargo fmt
  --check`, clippy with `-D warnings`, 268 tests.

## 2026-12-08: reasoning effort as offering data

The SuperChat kit moved model knowledge out of its adapters; which reasoning levels a model accepts, its default and
where the effort goes on the vendor's wire now live on the router's offerings. All four backends (TypeScript, Go,
Python, Rust) implement it from the same conformance data.

- **Contract.** `Invocation` gains optional `reasoning: {effort}` with effort `minimal`, `low`, `medium`, `high` or
  `xhigh` (`ReasoningLevel`; strict, anything else is 400 `invalid_request`). `Offering` gains optional
  `reasoning: {levels, default?, wire}`: `levels` non-empty and unique, `default` in `levels`, `wire` one of
  `openai.reasoning.effort`, `anthropic.output_config.effort`, `openai_chat.reasoning_effort`, `gemini.thinking_level`.
  Stored inside the service JSON, so no migration.
- **Next to 0.5.0's `reasoning_effort`.** The top-level `reasoning_effort` (`low`, `medium`, `high`; a provider
  capability, OpenAI only) is unchanged. The two are exclusive: a request with both is 400 `invalid_request`. On
  OpenAI both land on the same `reasoning.effort` field.
- **Routing.** With `reasoning`, an offering without the capability or whose `levels` lack the effort is excluded as
  `reasoning_unsupported` (after `output_limit`; in Rust and Go before `structured_output_unsupported`). If nothing is
  left and any offering was excluded that way, the router answers 422 `unsupported_capability` naming the effort
  (owner decision: strict, no nearest-level mapping). Without `reasoning` nothing changes and no default is injected.
- **Adapters.** Providers declare the wires they write (`reasoningWires` in TypeScript, `contracts.ReasoningProvider`
  in Go, `reasoning_wires` in Python, `Provider::reasoning_wires` in Rust). After the provider capability filter
  (`capability_unsupported`), a remaining candidate whose wire its provider does not serve is 422
  `unsupported_capability` before any reservation (Rust and Go check this before the health book's cooling, since it
  is a configuration error); the adapter itself also refuses it as a definitive `unsupported_capability` without
  calling upstream. OpenAI Responses gets `reasoning: {effort}`; Anthropic Messages gets `thinking: {type: "adaptive"}`
  plus `output_config.effort`, in the same `output_config` object as structured output's `format`, alongside the
  automatic-caching `cache_control` (`budget_tokens` is never sent). The mock providers serve every wire. No Chat
  Completions wire is written yet, so that wire is refused with 422 (the Gemini wire followed in the entry above).
- **HTTP.** Error bodies carry `message` when the server has an explanation (only this 422 so far), next to the
  existing `details`. `GET /v1/services` lists `reasoning.levels`: the intersection across enabled offerings in effort
  order, omitted when any enabled offering lacks the capability, no offering is enabled, or the intersection is empty.
  `GET /v1/models` stays unimplemented.
- **Conformance.** `contracts.v1.json` +12 service and +13 invocation cases (both spellings together and
  `reasoning_effort: "xhigh"` are refused); `routing.v1.json` +86 cases (80 random with random capabilities and
  efforts, 6 hand-written); `dataplane.v1.json` +2 scenarios; `tools.v1.json` +2 request bodies per provider (a
  request case may now carry its own `offering`, which the Go and Rust runners honour). The Rust copies take the new
  cases right after the reference's, before the Rust-only extras.
- **Not covered.** (Anthropic's sampling limits under thinking: covered in the entry above.) Replaying an Anthropic tool-use turn with
  thinking on may need the earlier thinking blocks, which the router does not keep. Nothing here was run against a
  live upstream.
- **Gate (Windows host, local PostgreSQL 18 on 25432 because Docker did not start).** TypeScript: typecheck, format,
  213 tests, none skipped. Go: gofmt, vet, all packages with PostgreSQL required, without `-race` (the only C compiler
  is a 32-bit MinGW, so cgo cannot build). Python: ruff, ruff format, mypy, 563 tests with PostgreSQL required, run
  with `PYTHONUTF8=1` and a selector event loop (psycopg async refuses the Windows Proactor loop; neither workaround is
  in the repo). Rust: `cargo fmt --check`, clippy with `-D warnings`, 262 tests with PostgreSQL required.

## 2026-11-07

Found and fixed:

- **Usage with missing counters was billed as free (Go and Python providers).** The TypeScript adapters refuse a
  completed response whose usage lacks `input_tokens` or `output_tokens` (`NaN` fails `Meters.parse`). Go decoded a
  missing counter to `0` and Python defaulted it to `0`, so a response with `usage: {}` settled at zero cost. Both now
  refuse it with `invalid_usage` (outcome unknown, funds stay held). Malformed or negative counters, including cache
  counters, are refused the same way, and Anthropic's `message_delta` may still complete counters that
  `message_start` lacked. Regression tests in both languages.
- **Go credit-rates endpoint had no HTTP test.** Added: publish, stale version (409), malformed bodies, scope.
- **Formatting drift** in two TypeScript files, which `format:check` flagged.

Added: the local gate above; Go and Python database-backed keys with write revalidation (interop-tested with keys
issued by the TypeScript control plane); Python data plane and ASGI server; translated READMEs moved to `docs/i18n/`.

## Contracts the backends must keep in step

- `conformance/*.json` is normative. Change behaviour there first, then in every backend.
- Postgres migrations are byte-identical in `packages/adapters/storage-postgres/migrations`,
  `backends/go/store/postgres/migrations` and `backends/python/src/super_router/stores/migrations`; tests enforce it.
- Provider failure classification is one table (`conformance/failure.v1.json`): a client error other than `408` is
  definitive (the offering's own faults, 401/402/403/404/429 and the key, credit, region and model messages, are also
  retryable on another offering; the rest are the request's) and everything else, every 5xx and `408` included, is
  unknown and keeps the reservation held; redirects are never followed; usage must be complete or the outcome is
  unknown.
- Money is decimal strings and exact integers. No floats in pricing or settlement.
- Reasoning effort (all four backends): `Invocation.reasoning.effort` and `Offering.reasoning {levels, default?, wire}` parse identically
  (`contracts.v1.json`); routing excludes with `reasoning_unsupported` right after `output_limit` (`routing.v1.json`);
  no candidate left with any `reasoning_unsupported` exclusion is 422 `unsupported_capability` with a `message`, and so
  is a candidate whose provider does not serve the offering's `wire` (`dataplane.v1.json` and per-backend tests).
  Adapters hold no model knowledge: they write the effort only where `wire` says and send nothing when it is absent.

## Open

- Payments, subscriptions and the control plane (members, keys, plans) exist only in TypeScript. Go and Python can run
  in cloud mode against the TypeScript-managed tables (`SUPERROUTER_AUTH=database`), which is the cheaper path.
- Providers are tested against fake upstreams only, not the live OpenAI, Anthropic and Gemini APIs.
- **Language lag** (2026-11-26; table in `backends/README.md`, files in `conformance/README.md`). The TypeScript
  reference lacks what Rust and Go grew (rate cards, the health book, Gemini, custom units);
  Python additionally lacks tool calling, images and rate cards. Python is allowed to lag Go and Rust; the lag is
  documented, not hidden. Entries below this list mark what each later change closed.
- **Prompt caching** (2026-11-26): `cache: {mode: "auto"}` makes the Anthropic adapter send a top-level `cache_control`
  (5 minutes). Off unless asked for; whether it should be the default is the owner's call, because the first write costs
  1.25 times the input price. A 1-hour write needs a fifth meter (`Meters`, `charge()`, `pricing.v1.json`) and is not built.
- No benchmarks for the Go and Python stores yet; the memory stores scan per tenant.
- Python JSON number text differs from Go and TypeScript for integral floats (`1.0` vs `1`) in the dry-run `score`;
  values are equal.

## Rounds of 15 (audit, fix, local gate, push)

### Round 2 (2026-11-08): request bodies in the TypeScript handler

- **Chunked bodies were buffered before the size check.** `rawBody` compared `Content-Length` with the 256 kB limit and
  then called `arrayBuffer()`, so a request with no `Content-Length` (chunked) was read in full first. The payment
  notification route reads its body before any authentication, so an anonymous client could make the process buffer an
  unbounded body. The body is now read chunk by chunk and the stream is cancelled the moment it passes the limit
  (413 `body_too_large`). A test feeds an endless stream: before the fix it never ended, now it answers 413 after reading 256 kB.
- The Go (`http.MaxBytesReader`) and Python (running total in the ASGI receive loop) servers already bounded the read.
- Gate: `npm run typecheck`, `format:check`, all 141 tests against a real PostgreSQL (none skipped).

### Round 6 (2026-11-08) — empty keys and Unicode digits

* Audit: the authentication path and body-length parsing of the Go, Python and TypeScript servers.
  The shipped binaries validate the key shape, but the libraries did not: `StaticKeys` / `keys` with an
  empty secret (what an unset variable produces) authenticated a request that sent no credentials at all,
  in all three languages. Separately, the Python server called `int()` after `str.isdigit()` on
  `Content-Length` (and the CLI on the port), and `"²".isdigit()` is true, so a hostile header became a 500.
* Fix: an empty token is refused before any key is compared (Go, Python, TypeScript); length and port
  parsing is ASCII-only.
* Tests: one per language (`TestStaticKeysRefuseAnEmptyToken`, `test_static_keys_refuse_an_empty_token`,
  and the TypeScript case in `router-frameworks.test.ts`).
* Gate: TypeScript typecheck, format and 142 tests with PostgreSQL; Go gofmt, vet and race tests; Python
  ruff and 249 tests. `mypy` reports one error at `__main__.py:132` ("Server has type Any") that is the same
  without this change; this host has no project virtualenv, so it is environmental and was not chased.

### Round 10 (2026-11-08) — Go SSE reader bounded per line

* Audit: the SSE readers behind the provider adapters in all three languages. TypeScript and Python check
  the buffer after every chunk. Go's `Read` used `ReadString('\n')` and checked the frame size only after the
  line was complete, so an upstream that sent bytes without ever sending a newline was buffered until the
  stream ended: the 2 MB cap did not hold for the one case it exists for.
* Fix: lines are read with `ReadSlice` in buffer-sized pieces and abandoned the moment they pass the frame
  budget (`ErrFrameTooLarge`, mapped to `stream_frame_too_large` by the adapters).
* Test: `TestALineThatNeverEndsIsCutOffNotBuffered` (an endless reader; asserts the error and that at most
  2 MB plus one buffer was read). It was not run against the old code: that code would not stop.
* Gate: `scripts/check-all.sh go` (gofmt, vet, race tests) passes.

### Round 13 (2026-11-08) — provider names that collide with Object.prototype

* Audit: user- or operator-controlled strings used as keys into plain objects (a grep across the four repos,
  after round 12 found that class in the editor). Editor renderers and chat jobs already guard or tolerate
  it. The router core did not: `this.providers[offering.provider]` finds `Object.prototype` members, and the
  offering id pattern allows `constructor`, `toString` and similar. Such an offering passed the
  `provider_unavailable` (503) check and then failed with a `TypeError` after the funds had been reserved.
  It needs an admin to publish the offering, so the exposure is small, but the guard exists to catch it.
* Fix: one `providerFor()` that uses own keys only, used by both checks. Go and Python use real maps and are
  unaffected.
* Test: `router-frameworks.test.ts` (fails without the fix, `provider_unavailable` with it).
* Gate: `scripts/check-all.sh ts` (typecheck, format check, tests with PostgreSQL) passes.

### Round 14 (2026-11-16) — null usage counters in the Go Anthropic adapter

* Audit: found while porting the adapter to Rust. `message_delta` carries the final counters and overwrites what
  `message_start` reported. Go decoded each counter with `json.Unmarshal(raw, &n)`, which accepts `null` and leaves
  `n` at 0 without an error, so `"output_tokens": null` replaced the real count with 0 and the call settled as if no
  tokens were used (billed as free). The same held for `input_tokens` and both cache counters. This is the same class
  as the missing-counters fix of 2026-11-07. The TypeScript adapter already refused it.
* Fix: counters go through `counter`, which refuses `null` as well as anything that is not a JSON integer
  (`invalid_usage`, outcome unknown, funds stay held). The OpenAI adapter needs no change: its required counters are
  pointers, so `null` already reads as missing.
* Tests: four table cases (one per counter) and `TestNullCounterCannotZeroARealCount`, which streams a full response
  and asserts nothing is billed. Both fail on the old code: the stream settled with `output = 0`.
* Gate: `gofmt`, `go vet` and `go test -race ./...` pass with PostgreSQL required.
