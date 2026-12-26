import { test } from "node:test";
import assert from "node:assert/strict";
import {
  fromAtoms,
  perMillion,
  toAtoms,
} from "@supersolutions/super-router-contracts";

test("credits and atoms convert exactly in both directions", () => {
  assert.equal(toAtoms("2.5"), "2500000000");
  assert.equal(toAtoms(" 0.000000001 "), "1");
  assert.equal(toAtoms("12."), "12000000000");
  assert.equal(toAtoms("0"), "0");
  for (const bad of [
    "",
    ".5",
    "-1",
    "1,200",
    "1e3",
    "0.0000000001",
    "9".repeat(22),
  ])
    assert.equal(toAtoms(bad), null, bad);
  assert.equal(fromAtoms("2500000000"), "2.5");
  assert.equal(fromAtoms(-500000000n), "-0.5");
  assert.equal(fromAtoms("0"), "0");
  assert.equal(fromAtoms("-0"), "0");
  assert.equal(fromAtoms("12000000000"), "12");
  assert.equal(fromAtoms("1234567000000001"), "1234567.000000001");
  for (const bad of ["", "1.5", " 1", "0x10"])
    assert.throws(() => fromAtoms(bad), TypeError, bad);
});

test("a price per its own unit is shown per million tokens, rounded up", () => {
  const price = {
    input: "2",
    cached: "1",
    cache_write: "0",
    output: "8",
    per: 1,
  };
  assert.deepEqual(perMillion(price), {
    input: "2000000",
    cached: "1000000",
    cache_write: "0",
    output: "8000000",
  });
  assert.equal(perMillion({ ...price, input: "1", per: 3 }).input, "333334");
});
