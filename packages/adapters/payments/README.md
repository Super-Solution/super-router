# @supersolutions/super-router-payments

Stripe, Epay V1 and OEN hosted-checkout payment adapters for SuperRouter.

Hosted-checkout adapters behind one `PaymentAdapter` interface: `StripePayments`, `EpayV1Payments` and `OenPayments`, plus the signature helpers they use (`verifyHmac`, `epaySign`). A signed payment event grants credit once, however many times it is delivered.

```bash
npm install @supersolutions/super-router-payments
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-payments')`.

```ts
import { StripePayments } from "@supersolutions/super-router-payments";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
