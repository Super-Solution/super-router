# @supersolutions/super-router-storage-postgres

PostgreSQL store for SuperRouter: migrations, tenant scoping, accounts, buckets, journal, requests, outbox and recovery.

The durable `DataStore` (`PostgresStore`) and the control plane (`ControlPlane`). `migrate()` creates the schema; every query is scoped to the caller's workspace and environment; the same conformance scenarios as the in-memory store run against it.

```bash
npm install @supersolutions/super-router-storage-postgres
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-storage-postgres')`.

```ts
import { PostgresStore } from "@supersolutions/super-router-storage-postgres";

const store = new PostgresStore(process.env.DATABASE_URL);
await store.migrate();
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
