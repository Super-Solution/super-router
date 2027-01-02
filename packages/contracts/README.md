# @supersolutions/super-router-contracts

Runtime schemas (zod), types, errors and the SSE parser of SuperRouter.

The shared vocabulary of SuperRouter: the request and service schemas (`Invocation`, `Service`, `Offering`, `Price`, `Meters`), the errors (`RouterError`), failure classification (`classifyFailure`) and the server-sent-events parser. Every other package depends on it; the Go, Python and Rust data planes are tested against the same `conformance/` data.

```bash
npm install @supersolutions/super-router-contracts
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-contracts')`.

```ts
import { Invocation, Service, classifyFailure } from "@supersolutions/super-router-contracts";

const call = Invocation.parse(input); // throws on a request that does not match the schema
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
