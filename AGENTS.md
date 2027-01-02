# Agent guide: super-router

One behaviour, four implementations: TypeScript (the reference, `packages/` and `backends/typescript/`), Go,
Python and Rust (`backends/<language>/`). They are held together by the shared data in `conformance/`.

## Change rules

- A behaviour change lands in all four, with its conformance case. Export scripts are `scripts/export-*`.
- Error codes: add the code with a `message` and a `hint` to `conformance/errors.v1.json`, then run
  `node scripts/export-errors.mjs`. `tests/errors.test.ts` fails on a code without an entry.
- A new HTTP route goes into `scripts/contracts.ts`; run `npm run contracts`. `tests/openapi.test.ts` fails when
  the handler and `docs/generated/openapi.json` differ.
- Packages are released together at one version (`docs/NPM-PUBLISHING.md`, `docs/CRATES-PUBLISHING.md`). Only the
  owner publishes.

## Checks

The database is PostgreSQL on `127.0.0.1:25432` (`npm run db:up`).

```sh
npm ci && npm run typecheck && npm run format:check && npm test   # TypeScript
scripts/check-all.sh                                              # TypeScript, Go and Python, database tests required
cd backends/go && go test ./...
cd backends/python && ruff check . && mypy && python -m pytest -q   # pip install -e ".[dev]"
cd backends/rust && cargo test && cargo clippy --all-targets && cargo fmt --check
```

Give the Rust tests their own database (`DATABASE_URL`): their migrations fail on one the TypeScript tests
have already migrated.
