import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer, type Server } from "node:http";
import { SuperRouterClient } from "@supersolutions/super-router-sdk";

// A server that answers every request the way a broken proxy or gateway in front of the Router would.
async function serve(
  answer: (res: import("node:http").ServerResponse) => void,
): Promise<{ url: string; close: () => void }> {
  const server: Server = createServer((_req, res) => answer(res));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const port = (server.address() as { port: number }).port;
  return { url: `http://127.0.0.1:${port}`, close: () => server.close() };
}

const failure = async (client: SuperRouterClient) => {
  try {
    await client.getRequest("r1");
  } catch (e) {
    return e as Error & {
      status?: number;
      retryable?: boolean;
      request_id?: string;
    };
  }
  assert.fail("the call should have thrown");
};

test("SDK: a gateway error page keeps its status instead of a JSON syntax error", async () => {
  const s = await serve((res) => {
    res.writeHead(502, {
      "Content-Type": "text/html",
      "x-request-id": "req_gw",
    });
    res.end("<html>Bad Gateway</html>");
  });
  try {
    const e = await failure(new SuperRouterClient(s.url, "k"));
    assert.equal(e.message, "http_error");
    assert.equal(e.status, 502);
    assert.equal(e.retryable, true);
    assert.equal(e.request_id, "req_gw");
  } finally {
    s.close();
  }
});

test("SDK: an empty or non-object error body is still an http_error with its status", async () => {
  for (const [status, body, retryable] of [
    [500, "", false],
    [429, "null", true],
    [400, "[]", false],
    [404, '"nope"', false],
  ] as const) {
    const s = await serve((res) => {
      res.writeHead(status, { "Content-Type": "application/json" });
      res.end(body);
    });
    try {
      const e = await failure(new SuperRouterClient(s.url, "k"));
      assert.equal(e.message, "http_error", body);
      assert.equal(e.status, status);
      assert.equal(e.retryable, retryable, `${status} ${body}`);
    } finally {
      s.close();
    }
  }
});

test("SDK: the Router's own error is passed through unchanged", async () => {
  const s = await serve((res) => {
    res.writeHead(409, { "Content-Type": "application/json" });
    res.end(
      JSON.stringify({
        error: {
          code: "idempotency_conflict",
          request_id: "req_1",
          retryable: false,
          details: { a: 1 },
        },
      }),
    );
  });
  try {
    const e = await failure(new SuperRouterClient(s.url, "k"));
    assert.equal(e.message, "idempotency_conflict");
    assert.equal(e.status, 409);
    assert.equal(e.retryable, false);
    assert.equal(e.request_id, "req_1");
  } finally {
    s.close();
  }
});

test("SDK: a 303 with no Location is refused, not followed to an empty id", async () => {
  const s = await serve((res) => {
    res.writeHead(303);
    res.end();
  });
  try {
    const client = new SuperRouterClient(s.url, "k");
    await assert.rejects(client.getRequest("r1"), { message: "bad_redirect" });
  } finally {
    s.close();
  }
});
