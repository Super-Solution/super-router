# @supersolutions/super-router-storage-memory

In-memory Store for SuperRouter: development, tests and embedded use. Single process, not durable.

The reference `Store`. It follows the same `conformance/dataplane.v1.json` scenarios as the PostgreSQL store, so what you learn here holds there. State lives in the process: use it for development, tests and embedding, not for money you cannot lose.

```bash
npm install @supersolutions/super-router-storage-memory
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-storage-memory')`.

```ts
import { MemoryStore } from "@supersolutions/super-router-storage-memory";

const store = new MemoryStore(Date.now); // pass a virtual clock in tests
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
