# @supersolutions/super-router-provider-openai

OpenAI Responses text-streaming provider for SuperRouter.

An `OpenAIProvider` for the Responses API with streaming, usage normalised to SuperRouter meters (`normalizeOpenAI`) and messages mapped in (`toOpenAIInput`).

```bash
npm install @supersolutions/super-router-provider-openai
```

ESM only: from CommonJS, `require()` fails with `ERR_PACKAGE_PATH_NOT_EXPORTED`; use `import`, or `await import('@supersolutions/super-router-provider-openai')`.

```ts
import { OpenAIProvider } from "@supersolutions/super-router-provider-openai";
```

Part of [SuperRouter](https://github.com/Super-Solution/super-router): the architecture, the other packages and the shared conformance data are in the repository README.

License: Apache-2.0.
