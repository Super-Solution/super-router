# @supersolutions/super-router-worker

Recovery worker for SuperRouter: releases expired reservations, re-settles usage, advances subscription periods.

The background half of a SuperRouter deployment. `runRecoveryWorker` (or the `super-router-worker` binary) settles or releases reservations that expired, re-settles usage that was recorded but not settled, and advances subscription periods. Run one next to the server.

```bash
npm install @supersolutions/super-router-worker
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-worker')`.

```ts
import { runRecoveryWorker } from "@supersolutions/super-router-worker";
```

A failed pass (a database restart, a failover) rejects `runRecoveryWorker` unless you pass `onError`: with it the worker reports the error and tries again after `intervalMs`. The `super-router-worker` binary does that.

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
