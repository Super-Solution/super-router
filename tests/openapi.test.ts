import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../", import.meta.url);
const spec = JSON.parse(
  readFileSync(new URL("docs/generated/openapi.json", root), "utf8"),
);
const handler = readFileSync(
  new URL("backends/typescript/server/src/handler.ts", root),
  "utf8",
);

const shape = (path: string) => path.replace(/\{\w+\}/g, "{}");

/** Every path the handler matches: its string routes, and its patterns with each alternative written out. */
function routed(): Set<string> {
  const found = new Set<string>();
  for (const [, path] of handler.matchAll(
    /(?:path === |^\s*)"(\/v1\/[a-z/-]+)"(?:\)|:)/gm,
  ))
    found.add(path!);
  for (const [, pattern] of handler.matchAll(/\/\^(\\\/v1.+?)\$\//g)) {
    let paths = [pattern!.replaceAll("\\/", "/").replaceAll("([^/]+)", "{}")];
    // (a|b) is required, (\/a)? is optional.
    for (let group; (group = /\(([^()]+)\)(\?)?/.exec(paths[0]!));) {
      const choices = group[1]!.split("|").concat(group[2] ? [""] : []);
      paths = paths.flatMap((p) =>
        choices.map((c) => p.replace(group![0], c.replaceAll("\\/", "/"))),
      );
    }
    for (const path of paths) found.add(path);
  }
  return found;
}

test("the OpenAPI document lists exactly the routes the handler serves", () => {
  const served = [...routed()].sort();
  const documented = Object.keys(spec.paths).map(shape).sort();
  assert.ok(served.length > 20, `only found ${served.length} routes`);
  assert.deepEqual(served, documented);
});
