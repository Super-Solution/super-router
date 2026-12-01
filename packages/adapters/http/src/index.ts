/** A fetch-style handler: the only contract a service has to implement to run under any framework. */
export type FetchHandler = (request: Request) => Response | Promise<Response>;

export interface AdapterOptions {
  /** Origin used to build absolute request URLs when the server cannot know it. Default `http://localhost`. */
  origin?: string;
  /** Called for an error thrown by the handler. Default: respond 500 with an empty JSON error. */
  onError?: (error: unknown) => Response | Promise<Response>;
  /**
   * How long a streaming response may make no progress, in milliseconds: one chunk that the client still has not taken
   * (its receive buffer is full and it is not reading). After that the connection is closed and the body cancelled, which
   * stops whatever feeds it. Default 30000. A client that keeps the connection open but stops reading would otherwise hold
   * the stream, and what it holds, until it closed.
   */
  streamStallMs?: number;
}

export const defaultOnError = (): Response =>
  new Response(JSON.stringify({ error: { code: "internal_error" } }), {
    status: 500,
    headers: { "content-type": "application/json" },
  });
