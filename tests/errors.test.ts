import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { errorHelp } from "../packages/contracts/src/index.js";

const root = new URL("../", import.meta.url);
const { codes, fallback } = JSON.parse(
  readFileSync(new URL("conformance/errors.v1.json", root), "utf8"),
);

test("every error code a server raises has a message and a hint", () => {
  const sources = execFileSync(
    "git",
    ["ls-files", "*.ts", "*.go", "*.py", "*.rs"],
    { cwd: root, encoding: "utf8" },
  )
    .split("\n")
    .filter((f) => f && !/test|conformance|scripts\/|examples\//.test(f));
  const raised =
    /(?:RouterError|NewError|fail|invalid|conflict|refuse|reject)(?:::new)?\(\s*"([a-z][a-z0-9_]+)"/g;
  const missing = new Set<string>();
  for (const file of sources)
    for (const [, code] of readFileSync(new URL(file, root), "utf8").matchAll(
      raised,
    ))
      if (!codes[code!]) missing.add(code!);
  assert.deepEqual([...missing], []);
  for (const [code, text] of Object.entries(codes) as [string, any][])
    assert.ok(text.message && text.hint, code);
});

test("each language ships the same error texts", () => {
  execFileSync("node", ["scripts/export-errors.mjs", "--check"], { cwd: root });
});

test("an unknown code still says what to do", () => {
  assert.deepEqual(errorHelp("not_a_real_code"), fallback);
  assert.deepEqual(errorHelp("toString"), fallback);
});
