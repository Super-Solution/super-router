# @supersolutions/super-router-sdk

HTTP client for a SuperRouter server: requests, SSE streaming, replay state and cancellation.

A small `fetch`-based client (`SuperRouterClient`) for the HTTP and SSE API that `super-router-server` serves: `infer` and `stream` an invocation, `getRequest` and `cancel` it, and the management calls (customers, keys, plans, subscriptions, credits). Each write takes an idempotency key, so a retry replays the first answer instead of running twice. Errors that are not a SuperRouter error body (an HTML 502 from a proxy, say) come back as an `http_error` with the status and request id.

```bash
npm install @supersolutions/super-router-sdk
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-sdk')`.

```ts
import { SuperRouterClient } from "@supersolutions/super-router-sdk";

const client = new SuperRouterClient("https://router.example.com", apiKey);
const reply = await client.infer(invocation, idempotencyKey);
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
