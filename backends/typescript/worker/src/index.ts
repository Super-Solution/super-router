import type {
  ControlPlane,
  PostgresStore,
} from "@supersolutions/super-router-storage-postgres";

export interface RecoveryWorkerOptions {
  /** Stop the loop when aborted. */
  signal?: AbortSignal;
  /** Delay between recovery passes, in milliseconds. Default 1000. */
  intervalMs?: number;
  /** Called with the number of requests recovered in a pass (only when > 0). */
  onRecovered?: (count: number) => void;
  /**
   * Called when a pass fails (a database blip, a failover). With it the worker reports the error and tries again after
   * `intervalMs`; without it the error ends the loop and rejects, as before.
   */
  onError?: (error: unknown) => void;
}

/**
 * Releases expired reservations, re-settles confirmed usage and advances
 * subscription periods until `signal` aborts. The caller owns the store and
 * closes it afterwards.
 */
export async function runRecoveryWorker(
  store: PostgresStore,
  control: ControlPlane,
  options: RecoveryWorkerOptions = {},
): Promise<void> {
  const { signal, intervalMs = 1000, onRecovered, onError } = options;
  while (!signal?.aborted) {
    try {
      const n = await store.recover();
      await control.advancePeriods();
      if (n) onRecovered?.(n);
    } catch (error) {
      if (!onError) throw error;
      onError(error);
    }
    // Aborted during the pass: an abort that already happened never fires again, so do not wait for it.
    if (signal?.aborted) break;
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, intervalMs);
      signal?.addEventListener(
        "abort",
        () => {
          clearTimeout(timer);
          resolve(undefined);
        },
        { once: true },
      );
    });
  }
}
