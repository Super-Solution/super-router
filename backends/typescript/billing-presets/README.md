# @supersolutions/super-router-billing-presets

Server-only billing presets for SuperRouter: preset validation, idempotent publishing and a customer billing BFF.

Server-side helpers for selling credit: `validatePreset` and `publishPreset` (idempotent), `compileCreditPrice` and `publishCreditRateVersion` for credit-rate versions, and `createCustomerBillingBFF`, the backend-for-frontend that `super-router-ui` talks to. Keep it on your server: sessions are ephemeral and bearer keys never leave that process.

```bash
npm install @supersolutions/super-router-billing-presets
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-billing-presets')`.

```ts
import { createCustomerBillingBFF } from "@supersolutions/super-router-billing-presets";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
