import test from "node:test";
import assert from "node:assert/strict";
import {
  PostgresStore,
  LOCAL_DATABASE_URL,
} from "@supersolutions/super-router-storage-postgres";

// Reads that grow with request history must have an index, or each settlement scans every attempt and the
// recent-requests list scans and sorts every request (36 ms and 4.5 s at 600,000 attempts / 300,000 requests).
test("the queries that grow with request history are served by indexes", async () => {
  const store = new PostgresStore(
    process.env.DATABASE_URL ?? LOCAL_DATABASE_URL,
  );
  try {
    await store.migrate();
    const names = (
      await store.pool.query(
        "SELECT indexname FROM pg_indexes WHERE tablename IN ('sr_requests','sr_attempts','sr_buckets','sr_entitlements','sr_refunds')",
      )
    ).rows.map((r) => r.indexname);
    for (const name of [
      "sr_attempts_request",
      "sr_requests_page",
      "sr_requests_customer_time",
      "sr_buckets_account",
      "sr_entitlements_bucket",
      "sr_buckets_expiring",
      "sr_refunds_request",
    ])
      assert.ok(names.includes(name), name + " is missing");
  } finally {
    await store.close();
  }
});
