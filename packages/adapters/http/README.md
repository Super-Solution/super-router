# @supersolutions/super-router-fetch-adapters

Mount a fetch-style handler ((Request) => Response) on Node http, Express and Fastify. No framework dependency.

Bridges a `(Request) => Response` handler, which is what `super-router-server` exposes, onto the Node `http` module (`/node`), Express (`/express`) and Fastify (`/fastify`). Streaming responses are written as they arrive.

```bash
npm install @supersolutions/super-router-fetch-adapters
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-fetch-adapters')`.

```ts
import { nodeListener } from "@supersolutions/super-router-fetch-adapters/node";
import { createServer } from "node:http";

createServer(nodeListener(handler)).listen(8080);
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
