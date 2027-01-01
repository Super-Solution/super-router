# @supersolutions/super-router-server

HTTP and SSE server for SuperRouter: createRouterServer and payment integration wiring.

Serves the SuperRouter API over HTTP and server-sent events. `createRouterHandler` gives a fetch-style handler you can mount anywhere (see `super-router-fetch-adapters`); `createRouterServer(router, store, keys)` returns a plain `node:http` server around it; `paymentIntegrations` wires the payment adapters in.

```bash
npm install @supersolutions/super-router-server
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-server')`.

```ts
import { createRouterServer } from "@supersolutions/super-router-server";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
