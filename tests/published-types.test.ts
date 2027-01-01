// A published .d.ts that names a package must bring that package's types with it: a consumer
// installs only `dependencies`, and an untyped import fails under `strict` (TS7016).
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { builtinModules, createRequire } from "node:module";
import { join } from "node:path";
import test from "node:test";

const root = join(import.meta.dirname, "..");
const workspaces: string[] = JSON.parse(
  readFileSync(join(root, "package.json"), "utf8"),
).workspaces;
const dirs = workspaces.flatMap((pattern) =>
  pattern.endsWith("/*")
    ? readdirSync(join(root, pattern.slice(0, -2))).map((name) =>
        join(root, pattern.slice(0, -2), name),
      )
    : [join(root, pattern)],
);

/** Whether the installed package ships its own declarations. */
function typed(name: string, from: string): boolean {
  const resolve =
    createRequire(join(from, "package.json")).resolve.paths(name) ?? [];
  const found = resolve
    .map((base) => join(base, name))
    .find((dir) => existsSync(join(dir, "package.json")));
  if (!found) return true;
  const manifest = readFileSync(join(found, "package.json"), "utf8");
  return (
    /"types"|"typings"/.test(manifest) || existsSync(join(found, "index.d.ts"))
  );
}

test("published declarations only import packages whose types a consumer gets", () => {
  const problems: string[] = [];
  let seen = 0;
  for (const dir of dirs) {
    if (
      !existsSync(join(dir, "package.json")) ||
      !existsSync(join(dir, "dist"))
    )
      continue;
    const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    if (pkg.private) continue;
    const declared = { ...pkg.dependencies, ...pkg.peerDependencies };
    for (const file of readdirSync(join(dir, "dist"), {
      recursive: true,
    }) as string[]) {
      if (!file.endsWith(".d.ts")) continue;
      seen++;
      for (const [, spec = ""] of readFileSync(
        join(dir, "dist", file),
        "utf8",
      ).matchAll(/(?:\bfrom\s+|\bimport\()["']([^."'][^"']*)["']/g)) {
        if (!spec) continue;
        const name = spec
          .split("/")
          .slice(0, spec.startsWith("@") ? 2 : 1)
          .join("/");
        if (
          name.startsWith("node:") ||
          builtinModules.includes(name) ||
          name === pkg.name ||
          name in (pkg.peerDependencies ?? {})
        )
          continue;
        if (!(name in declared))
          problems.push(
            `${pkg.name}: ${file} imports ${name}, not a dependency`,
          );
        else if (!typed(name, dir) && !(`@types/${name}` in declared))
          problems.push(
            `${pkg.name}: ${file} imports ${name}; add @types/${name} to dependencies`,
          );
      }
    }
  }
  assert.ok(seen > 0, "no built declarations found");
  assert.deepEqual([...new Set(problems)], []);
});
