# Super Router, Rust

The data plane in Rust: exact big-integer pricing, offering routing, idempotent admission with reserve and settle,
an HTTP API on axum, providers, and storage you can swap. The TypeScript packages are the reference and every crate
reproduces the data in [`conformance`](conformance), the same checks the Go and Python backends run on their copies of the shared data.

> **Its own schema and conformance data.** This backend carries its own PostgreSQL migrations
> ([`crates/store-postgres/migrations`](crates/store-postgres/migrations)) and its own copy of the shared data
> ([`conformance`](conformance)). It has features the TypeScript and Python backends in this repository do not have
> yet (see the language table in [`../README.md`](../README.md)); Go has most of them too and tests against this copy.
> Use a database of its own: the other backends' migration history is different.
> Eleven crates are on crates.io (`super-router-*`, released together at one version; see
> [`docs/CRATES-PUBLISHING.md`](../../docs/CRATES-PUBLISHING.md) and `Cargo.toml` for the current version).
> `super-router-cli` and `super-router-dataplane-test` are not published.

```
backends/rust
├── crates/pricing/            Charge, Bound, CompileCreditPrice (exact BigInt money)
├── crates/contracts/          wire types, strict parsing of untrusted JSON, canonical JSON for the idempotency digest
├── crates/routing/            route: hard limits, weighted scores, ordering (bit-exact IEEE scores)
├── crates/router/             Router::infer, the Store / DataStore / Authenticator ports, mock providers
├── crates/store-memory/       in-memory DataStore (tests, demos, single-process self-hosting)
├── crates/store-postgres/     PostgreSQL DataStore on sqlx, shared migrations
├── crates/sse/                bounded server-sent-events reader
├── crates/provider-openai/    Responses API
├── crates/provider-anthropic/ Messages API
├── crates/provider-gemini/    generateContent (Gemini API, Vertex AI)
├── crates/campaign/           extension: referral rebates and redeem codes on top of `grant` (not core, not published)
├── crates/server/             the HTTP API as an axum Router
├── crates/cli/                the `super-router-server` binary
└── crates/dataplane-test/     runs conformance/dataplane.v1.json against any DataStore, and tools.v1.json against providers
```

## Design notes

- **Providers are streams.** `Provider::invoke` returns a `Stream` of `ProviderEvent`s. Dropping the stream abandons
  the upstream call, which is how cancellation, timeouts and a vanished client stop a request. The router decides what
  a stop means: output already shown, or a lost outcome, keeps the hold for reconciliation and is never refunded.
- **Settlement outlives the caller.** `Router::infer` takes a `CancellationToken` that aborts the provider call only.
  Every storage call after funds are reserved runs to completion; the HTTP layer runs `infer` on its own task so a
  dropped connection cannot skip it.
- **Tool calling matches the reference.** Tools, tool choice, tool calls, tool results, image parts and several system
  messages parse and canonicalise as in TypeScript (`conformance/tools.v1.json`). `Provider::capabilities` says
  whether a provider carries tools and images; an invocation nobody can carry is refused with
  `422 unsupported_capability` before anything is reserved. A started tool call is output: a later failure is partial
  and never falls back. A call may carry an opaque `signature` (Gemini 3's `thoughtSignature`; Rust and Go only, the
  TypeScript reference does not know the key yet): it travels with the call and goes back unchanged on replay.
  `MockToolProvider` (`mock-tools` under `SUPERROUTER_MOCK=1`) scripts a tool call for demos.
  Inference bodies may be up to 10 MiB by default (`SUPERROUTER_MAX_BODY_BYTES`, or `Options::max_inference_body_bytes`), other routes 256 KB.
- **A refusal says whose fault it was.** `classify_failure(status, message)` returns a `FailureClass`: a failure that
  belongs to the offering (rejected key, retired model, empty account, blocked region, rate limit) is definitive and
  retryable, so the router tries the next offering; a refused request stops the call; a server error stays uncertain
  and keeps the hold (`../../conformance/failure.v1.json`, shared with every backend; the OpenAI, Anthropic and Gemini
  providers all read their refusals through it). `routing::HealthBook` plus `Router::with_health` skip offerings
  whose own failure is repeating, with class-based cooldowns and one half-open probe, and fail open when every
  candidate is cooling; off by default (`conformance/health.v1.json`, Rust and Go only). `ProviderCapabilities::structured_output` says
  whether a provider writes a `response_format` schema; a provider that ends an answer by content policy emits
  completion `filtered` and the result's `finish_reason` is `content_filter`. The health book is Rust and Go only.
- **Reasoning effort is offering data.** `Invocation::reasoning` (`{effort}`, one of `REASONING_LEVELS`: `minimal` to
  `xhigh`) routes only to offerings whose `Offering::reasoning` (`{levels, default?, wire}`) lists the effort; the
  others are excluded as `reasoning_unsupported`, and none left is `422 unsupported_capability` with an `error.message`
  naming the effort. `Provider::reasoning_wires` says which `wire` an adapter writes (OpenAI `reasoning.effort`;
  Anthropic adaptive thinking plus `output_config.effort`, in the same `output_config` as structured output's `format`);
  Gemini `generationConfig.thinkingConfig.thinkingLevel`, merged with the rest of `generationConfig`); a candidate
  whose wire its provider does not write is refused with 422 before anything is reserved. On the Anthropic wire,
  thinking's sampling limits exclude an offering when the request sends `temperature` or a `top_p` below 0.95
  (`reasoning_sampling_conflict`; none left is 422 naming the parameter); a forced `tool_choice` (`"required"` or a named tool) is refused with thinking too (`reasoning_tool_choice_conflict`, 422 naming it when none is left). `Offering::rejects` lists sampling controls a
  model refuses outright (`temperature`, `top_p`; `valid_rejects`): a call that sets one skips that offering
  (`parameter_rejected`, with or without an effort), and none left is `422 unsupported_parameter` with
  `details.parameter`, ahead of any `unsupported_capability`. `reasoning` and the older top-level `reasoning_effort` (a provider capability) are
  exclusive. `GET /v1/services` lists the levels every enabled offering shares. Same data as the other backends
  (`conformance/contracts`, `routing`, `dataplane` and `tools`).
- **Exposure.** `ADDR` defaults to `127.0.0.1:3410`, and the binary has no TLS and no limit on how long a client may
  take to send its request head: a connection that sends half a header stays open. The Go port closes it after 10 s,
  the TypeScript server (Node's default) after about 90 s. To serve anything beyond localhost, put a reverse proxy
  in front that terminates TLS and enforces header and body timeouts.
- **A limit per client address, when you ask for it.** `limited(handler(options), RateLimit::per_minute(n))` answers
  `429 rate_limited` with `Retry-After` before the key is checked; `GET /healthz` is not counted and IPv6 is counted
  per /64. It is off unless set (`SUPERROUTER_RATE_LIMIT_PER_MINUTE`): a data plane is usually called by one backend,
  which is one address. Behind your own proxies set `trusted_hops` (`SUPERROUTER_TRUSTED_PROXY_HOPS`), or every
  client is the proxy; `X-Forwarded-For` entries to the left of what those proxies wrote are never read. Counts are
  per process.
- **A base URL somebody else typed.** A provider built with `public_only()` calls only `https` to a public address,
  checks every address the name resolves to when connecting and ignores proxies; anything else is a definitive
  `endpoint_forbidden`. Use it for a tenant's own endpoint; your own `http://llm.internal` does not need it.
  `super_router_contracts::net::is_public_host` is the same rule for checking an address when it is saved.
- **Time is milliseconds since the epoch** (`i64`) at every port, so no date library is needed in the core.
- **Money is `BigInt` and decimal strings**, never floats. Scores are `f64` and match the reference bit for bit.
- Internal failures (`StoreError::Internal`) never reach a customer; they surface as `internal_error` or, once funds
  are reserved, `execution_unknown` with the hold kept.

## Test

```bash
cargo test --workspace                       # PostgreSQL tests skip when no database answers
SR_REQUIRE_POSTGRES=1 cargo test --workspace # fail instead of skip (use this in the gate)
cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check
scripts/check-all.sh rust                    # the same, from the repository root (set DATABASE_URL to its own database)
```

The PostgreSQL tests use `postgresql://superrouter:local-development-only@127.0.0.1:25432/superrouter` unless
`DATABASE_URL` is set (the repository's `docker compose` database).
