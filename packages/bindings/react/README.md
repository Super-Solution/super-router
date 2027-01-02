# @supersolutions/super-router-ui

React billing components for SuperRouter: pricing table, checkout status, credit balance, paywall and usage summary.

React components over a SuperRouter billing backend: `PricingTable`, `CreditBalance`, `SubscriptionCard`, `CheckoutStatus`, `Paywall` and `UsageSummary`, and `createBillingClient` to talk to the customer billing backend-for-frontend of `super-router-billing-presets`.

```bash
npm install @supersolutions/super-router-ui
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-ui')`.

```ts
import { PricingTable, createBillingClient } from "@supersolutions/super-router-ui";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
