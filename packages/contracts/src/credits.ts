// The ledger counts credits in atoms at a fixed scale. These turn atoms into what a person reads and types, exactly,
// with no floating point. What a credit is worth, and how an amount is dressed up, stay with the application.
import type { Price } from "./index.js";

/** Decimal places of a credit: 1 credit = 10^9 atoms. */
export const CREDIT_SCALE = 9;
export const CREDIT_ATOMS = 1_000_000_000n;

/**
 * Credits as a plain decimal ("2.5") to atoms ("2500000000"). Null for anything else: a sign, grouping commas, more
 * than nine decimals, or an amount too large for the ledger.
 */
export function toAtoms(credits: string): string | null {
  const m = /^(\d+)(?:\.(\d{0,9}))?$/.exec(credits.trim());
  if (!m) return null;
  const value =
    BigInt(m[1]!) * CREDIT_ATOMS +
    BigInt((m[2] ?? "").padEnd(CREDIT_SCALE, "0"));
  const text = value.toString();
  return text.length <= 30 ? text : null;
}

/** Atoms to credits as a plain decimal: 2500000000n -> "2.5", "-500000000" -> "-0.5". Throws on a non-integer. */
export function fromAtoms(atoms: string | bigint): string {
  if (typeof atoms === "string" && !/^-?\d+$/.test(atoms))
    throw new TypeError("atoms must be a whole number");
  const value = BigInt(atoms);
  const size = value < 0n ? -value : value;
  const fraction = (size % CREDIT_ATOMS)
    .toString()
    .padStart(CREDIT_SCALE, "0")
    .replace(/0+$/, "");
  return `${value < 0n ? "-" : ""}${size / CREDIT_ATOMS}${fraction && "." + fraction}`;
}

/**
 * A token price in atoms per one million tokens, whatever its own `per` is, rounded up as a charge is. For showing a
 * price; a charge is computed from the price itself.
 */
export function perMillion(
  price: Pick<Price, "input" | "cached" | "cache_write" | "output" | "per">,
): Record<"input" | "cached" | "cache_write" | "output", string> {
  const per = BigInt(price.per);
  const at = (atoms: string) =>
    ((BigInt(atoms) * 1_000_000n + per - 1n) / per).toString();
  return {
    input: at(price.input),
    cached: at(price.cached),
    cache_write: at(price.cache_write),
    output: at(price.output),
  };
}
