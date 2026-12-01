import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer, type Server } from "node:http";
import { connect, type AddressInfo } from "node:net";
import express from "express";
import Fastify from "fastify";
import { nodeListener } from "@supersolutions/super-router-fetch-adapters/node";
import { expressHandler } from "@supersolutions/super-router-fetch-adapters/express";
import { fastifyPlugin } from "@supersolutions/super-router-fetch-adapters/fastify";

let aborted = 0;
/** One handler, mounted everywhere: that is the contract under test. */
async function handler(request: Request): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname.endsWith("/echo")) {
    const text = await request.text();
    return Response.json(
      {
        method: request.method,
        path: url.pathname,
        query: url.search,
        type: request.headers.get("content-type"),
        text,
      },
      { status: 201, headers: { "x-custom": "1", "set-cookie": "a=1" } },
    );
  }
  if (url.pathname.endsWith("/stream")) {
    const encoder = new TextEncoder();
    let n = 0;
    const timer = {
      id: undefined as ReturnType<typeof setInterval> | undefined,
    };
    return new Response(
      new ReadableStream({
        start(controller) {
          request.signal.addEventListener("abort", () => {
            aborted++;
            clearInterval(timer.id);
            try {
              controller.close();
            } catch {
              /* already closed */
            }
          });
          controller.enqueue(encoder.encode("event: first\n\n"));
          timer.id = setInterval(() => {
            controller.enqueue(encoder.encode(`event: tick\ndata: ${++n}\n\n`));
            if (n === 3) {
              clearInterval(timer.id);
              controller.close();
            }
          }, 30);
        },
        cancel() {
          clearInterval(timer.id);
        },
      }),
      { headers: { "content-type": "text/event-stream" } },
    );
  }
  if (url.pathname.endsWith("/boom")) throw new Error("secret detail");
  return new Response(null, { status: 404 });
}

type Mount = {
  name: string;
  prefix: string;
  start: () => Promise<{ port: number; close: () => Promise<void> }>;
};
const listen = async (server: Server) => {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    port: (server.address() as AddressInfo).port,
    close: () =>
      new Promise<void>((r) => {
        server.closeAllConnections();
        server.close(() => r());
      }),
  };
};
const mounts: Mount[] = [
  {
    name: "node:http",
    prefix: "",
    start: () => listen(createServer(nodeListener(handler))),
  },
  {
    name: "express (no body parser)",
    prefix: "",
    start: () => listen(createServer(express().use(expressHandler(handler)))),
  },
  {
    name: "express (express.json + express.text, mounted under /api)",
    prefix: "/api",
    start: () => {
      const app = express();
      app.use(
        "/api",
        express.json(),
        express.text({ type: "*/*" }),
        expressHandler(handler),
      );
      return listen(createServer(app));
    },
  },
  {
    name: "fastify (prefix /svc)",
    prefix: "/svc",
    start: async () => {
      const app = Fastify();
      await app.register(fastifyPlugin(handler), { prefix: "/svc" });
      await app.listen({ port: 0, host: "127.0.0.1" });
      return {
        port: (app.server.address() as AddressInfo).port,
        close: () => app.close(),
      };
    },
  },
];

for (const mount of mounts) {
  test(`fetch adapter: ${mount.name}`, async () => {
    const { port, close } = await mount.start();
    const base = `http://127.0.0.1:${port}${mount.prefix}`;
    try {
      const json = '{"hello":"world"}';
      const echo = await fetch(base + "/echo?a=1", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: json,
      });
      assert.equal(echo.status, 201);
      assert.equal(echo.headers.get("x-custom"), "1");
      assert.match(echo.headers.get("set-cookie") ?? "", /a=1/);
      const body = (await echo.json()) as Record<string, string>;
      assert.equal(body.method, "POST");
      assert.equal(body.path, mount.prefix + "/echo");
      assert.equal(body.query, "?a=1");
      assert.deepEqual(JSON.parse(body.text!), { hello: "world" });

      assert.equal((await fetch(base + "/echo")).status, 201);
      assert.equal((await fetch(base + "/nothing")).status, 404);

      // Unhandled handler errors become a generic 500 with no detail.
      const boom = await fetch(base + "/boom");
      assert.equal(boom.status, 500);
      assert.deepEqual(await boom.json(), {
        error: { code: "internal_error" },
      });

      // Streaming: the first chunk arrives before the stream ends.
      const stream = await fetch(base + "/stream");
      assert.equal(stream.headers.get("content-type"), "text/event-stream");
      const reader = stream.body!.getReader();
      const first = await reader.read();
      assert.match(new TextDecoder().decode(first.value), /event: first/);
      let rest = "";
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        rest += new TextDecoder().decode(value);
      }
      assert.match(rest, /data: 3/);

      // A client that disconnects aborts request.signal.
      const before = aborted;
      const controller = new AbortController();
      const live = await fetch(base + "/stream", { signal: controller.signal });
      await live.body!.getReader().read();
      controller.abort();
      for (let i = 0; i < 50 && aborted === before; i++)
        await new Promise((r) => setTimeout(r, 20));
      assert.equal(aborted, before + 1);
    } finally {
      await close();
    }
  });
}

test("a client that stops reading does not hold a stream open: it is cut after streamStallMs and the body is cancelled", async () => {
  let cancelled = false;
  const chunk = new TextEncoder().encode("x".repeat(65536));
  const server = createServer(
    nodeListener(
      async () =>
        new Response(
          new ReadableStream<Uint8Array>({
            // 640 MB offered; a socket takes a few MB of it, then the writer waits for a client that never reads.
            pull(controller) {
              controller.enqueue(chunk);
            },
            cancel() {
              cancelled = true;
            },
          }),
          { headers: { "content-type": "text/event-stream" } },
        ),
      { streamStallMs: 300 },
    ),
  );
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const net = await import("node:net");
  const socket = net.connect(
    (server.address() as AddressInfo).port,
    "127.0.0.1",
  );
  try {
    await once(socket, "connect");
    socket.pause();
    socket.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n");
    const deadline = Date.now() + 5000;
    while (!cancelled && Date.now() < deadline)
      await new Promise((r) => setTimeout(r, 25));
    assert.equal(cancelled, true, "the stalled stream was never cancelled");
  } finally {
    socket.destroy();
    server.closeAllConnections();
    server.close();
  }
});

test("nodeListener: a response stream that fails costs that connection, not the process", async () => {
  const unhandled: unknown[] = [];
  const onUnhandled = (e: unknown) => unhandled.push(e);
  process.on("unhandledRejection", onUnhandled);
  const reported: unknown[] = [];
  const broken = () =>
    new Response(
      new ReadableStream({
        start(c) {
          c.enqueue(new TextEncoder().encode("event: a\n\n"));
        },
        async pull(c) {
          await new Promise((r) => setTimeout(r, 10));
          c.error(new TypeError("stream broke"));
        },
      }),
      { headers: { "content-type": "text/event-stream" } },
    );
  const server = createServer(
    nodeListener(broken, { onStreamError: (e) => reported.push(e) }),
  );
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as AddressInfo;
  try {
    const first = await fetch(`http://127.0.0.1:${port}/`);
    await first.text().catch(() => undefined);
    await new Promise((r) => setTimeout(r, 50));
    assert.deepEqual(unhandled, []);
    assert.equal(reported.length, 1);
    assert.match(String((reported[0] as Error).message), /stream broke/);
    // The server is still serving.
    const second = await fetch(`http://127.0.0.1:${port}/`);
    assert.equal(second.status, 200);
    await second.text().catch(() => undefined);
  } finally {
    process.off("unhandledRejection", onUnhandled);
    server.closeAllConnections();
    server.close();
  }
});

test("nodeListener: a request target that starts with // is a path, and one that names no URL is a 400", async () => {
  const seen: string[] = [];
  const server = createServer(
    nodeListener((request) => {
      seen.push(new URL(request.url).pathname);
      return new Response("ok");
    }),
  );
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as AddressInfo;
  const send = async (target: string) => {
    const socket = connect(port, "127.0.0.1");
    await once(socket, "connect");
    socket.write(
      `GET ${target} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: close\r\n\r\n`,
    );
    let reply = "";
    socket.on("data", (d) => (reply += d));
    await once(socket, "close");
    return reply;
  };
  try {
    // `//host/path` is not "host `host`, path `/path`": a proxy in front sees the path as sent, so must the handler.
    assert.match(await send("//host/path"), /^HTTP\/1.1 200/);
    assert.match(await send("//"), /^HTTP\/1.1 200/);
    assert.deepEqual(seen, ["//host/path", "//"]);
    for (const bad of ["http://", "http://["]) {
      const reply = await send(bad);
      assert.match(reply, /^HTTP\/1.1 400/);
      assert.match(reply, /"bad_request"/);
    }
    assert.equal(seen.length, 2, "the handler never saw the bad targets");
    assert.match(await send("/after"), /^HTTP\/1.1 200/);
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
