import test from "node:test";
import assert from "node:assert/strict";
import {
  PostgresStore,
  ControlPlane,
  LOCAL_DATABASE_URL,
} from "@supersolutions/super-router-storage-postgres";
import { runRecoveryWorker } from "@supersolutions/super-router-worker";

test("recovery worker loops until its signal aborts", async () => {
  const store = new PostgresStore(
    process.env.DATABASE_URL ?? LOCAL_DATABASE_URL,
  );
  try {
    await store.migrate();
    const control = new ControlPlane(store);
    const abort = new AbortController();
    let passes = 0;
    const original = store.recover.bind(store);
    store.recover = async () => {
      passes += 1;
      if (passes === 2) abort.abort();
      return original();
    };
    await runRecoveryWorker(store, control, {
      signal: abort.signal,
      intervalMs: 5,
    });
    assert.equal(passes, 2);
  } finally {
    await store.close();
  }
});

test("recovery worker survives a failed pass when onError is given, and rejects without it", async () => {
  const store = new PostgresStore(
    process.env.DATABASE_URL ?? LOCAL_DATABASE_URL,
  );
  try {
    await store.migrate();
    const control = new ControlPlane(store);
    const original = store.recover.bind(store);
    let passes = 0;
    const errors: unknown[] = [];
    const abort = new AbortController();
    store.recover = async () => {
      passes += 1;
      if (passes === 1) throw new Error("connection reset");
      if (passes === 3) abort.abort();
      return original();
    };
    await runRecoveryWorker(store, control, {
      signal: abort.signal,
      intervalMs: 5,
      onError: (e) => errors.push(e),
    });
    assert.equal(passes, 3);
    assert.equal(errors.length, 1);

    store.recover = async () => {
      throw new Error("down");
    };
    await assert.rejects(
      runRecoveryWorker(store, control, { intervalMs: 5 }),
      /down/,
    );
  } finally {
    await store.close();
  }
});

test("recovery worker stops at once when aborted during a pass", async () => {
  const store = new PostgresStore(
    process.env.DATABASE_URL ?? LOCAL_DATABASE_URL,
  );
  try {
    await store.migrate();
    const control = new ControlPlane(store);
    const abort = new AbortController();
    const original = store.recover.bind(store);
    store.recover = async () => {
      abort.abort();
      return original();
    };
    const started = Date.now();
    await runRecoveryWorker(store, control, {
      signal: abort.signal,
      intervalMs: 5_000,
    });
    assert.ok(Date.now() - started < 2_000);
  } finally {
    await store.close();
  }
});
