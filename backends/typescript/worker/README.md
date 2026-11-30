# @supersolutions/super-router-worker

Recovery worker for SuperRouter: releases expired reservations, re-settles usage, advances subscription periods.

The background half of a SuperRouter deployment. `runRecoveryWorker` (or the `super-router-worker` binary) settles or releases reservations that expired, re-settles usage that was recorded but not settled, and advances subscription periods. Run one next to the server.

```bash
npm install @supersolutions/super-router-worker
```

```ts
import { runRecoveryWorker } from "@supersolutions/super-router-worker";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
