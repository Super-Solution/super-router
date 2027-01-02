# @supersolutions/super-router-core

Routing, BigInt pricing and the reserve / execute / settle flow of SuperRouter, with mock providers.

The engine: `Router` reserves balance, routes an invocation to an offering, calls a provider and settles the real usage, in integer atoms (`charge`, `bound`). It talks to a `Store` / `DataStore` you pass in (see `super-router-storage-memory` and `super-router-storage-postgres`) and to providers you pass in (`super-router-provider-openai`, `super-router-provider-anthropic`, or the bundled `MockProvider`).

```bash
npm install @supersolutions/super-router-core
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-core')`.

```ts
import { Router, MockProvider } from "@supersolutions/super-router-core";
import { MemoryStore } from "@supersolutions/super-router-storage-memory";

const router = new Router(new MemoryStore(Date.now), { mock: new MockProvider("success") }, digestKey, Date.now);
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
