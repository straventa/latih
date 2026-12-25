/**
 * A small stand-in for `latih up` and the hosted sandbox: the built pages, the
 * control API of docs/design.md and the SNAP routes, around the wasm module.
 * `node tests/stub.ts <dist folder> <port> <path prefix>`
 */
import { readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { DemoApp, initSync, Sandbox } from "../src/wasm/latih_wasm.js";

const at = (path: string) => fileURLToPath(new URL(path, import.meta.url));
const key = (name: string) => readFileSync(at(`../../spec/keys/${name}.pem`), "utf8");
const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css",
  ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2",
};
const CLIENT_ID = "latih-client";
const CLIENT_SECRET = "test-client-secret-0123456789";
const APP = "http://127.0.0.1:3000";

export type Kind = "local" | "hosted" | "site";

function simulator(publicUrl: string) {
  initSync({ module: readFileSync(at("../src/wasm/latih_wasm_bg.wasm")) });
  const sandbox = new Sandbox(
    JSON.stringify({
      client_id: CLIENT_ID,
      client_secret: CLIENT_SECRET,
      app_public_key: key("rsa-public"),
      provider_private_key: key("rsa-next-private"),
      other_private_key: key("rsa-other-private"),
      seed: Array.from({ length: 32 }, () => Math.floor(Math.random() * 256)),
      callback_base_url: APP,
      public_url: publicUrl,
    }),
  );
  // Stands in for the developer's app, which the stub does not call over HTTP.
  const app = new DemoApp(
    JSON.stringify({
      client_id: CLIENT_ID,
      client_secret: CLIENT_SECRET,
      private_key: key("rsa-private"),
      provider_public_key: key("rsa-next-public"),
      callback_signing: "rsa",
    }),
  );
  function deliver(): void {
    for (const delivery of JSON.parse(sandbox.takeDue(Date.now())) as { id: number }[]) {
      const answer = JSON.parse(app.answer(JSON.stringify(delivery), Date.now())) as { status: number; body: string };
      sandbox.delivered(delivery.id, answer.status, Buffer.from(answer.body), Date.now());
    }
  }
  return { sandbox, deliver, setSigning: (signing: string) => app.setSigning(signing) };
}

export function stub(dist: string, port: number, prefix: string, kind: Kind): Server {
  const own = `http://127.0.0.1:${port}`;
  const root = `${own}${prefix.replace(/\/$/, "")}`;
  const made = kind === "site" ? null : simulator(root);

  function send(response: ServerResponse, status: number, type: string, body: string | Buffer): void {
    response.writeHead(status, {
      "Content-Type": type,
      "Content-Security-Policy": "frame-ancestors 'none'",
      "X-Content-Type-Options": "nosniff",
      "Cache-Control": "no-store",
    });
    response.end(body);
  }

  const json = (response: ServerResponse, status: number, body: unknown) =>
    send(response, status, "application/json", typeof body === "string" ? body : JSON.stringify(body));

  let callbackUrl = kind === "local" ? APP : "";
  let signing = "rsa";

  function control(request: IncomingMessage, response: ServerResponse, name: string, body: Buffer): void {
    const { sandbox, deliver, setSigning } = made!;
    const origin = request.headers.origin;
    if (origin && origin !== own) return json(response, 403, { error: "another origin" });
    if (request.method === "GET" && name === "view") {
      deliver();
      return json(response, 200, sandbox.view(Date.now()));
    }
    if (request.method === "GET" && name === "keys") {
      return json(response, 200, {
        client_id: CLIENT_ID,
        client_secret: CLIENT_SECRET,
        private_key: key("rsa-private"),
        provider_public_key: key("rsa-next-public"),
        callback_url: callbackUrl,
        callback_signing: signing,
        ...(kind === "hosted" ? { challenge_code: "latih-challenge-code", session_ends_at: "2026-12-26T10:00:00+07:00" } : {}),
      });
    }
    if (request.method === "POST" && name === "command") {
      if (request.headers["content-type"] !== "application/json") return json(response, 415, { error: "send JSON" });
      try {
        const outcome = sandbox.command(body.toString("utf8"), Date.now());
        deliver();
        return json(response, 200, outcome);
      } catch (error) {
        return json(response, 400, { error: (error as Error).message });
      }
    }
    if (request.method === "POST" && name === "signing") {
      signing = (JSON.parse(body.toString("utf8")) as { signing: string }).signing;
      sandbox.setConfig(JSON.stringify({ callback_signing: signing }));
      setSigning(signing);
      return json(response, 200, { callback_signing: signing });
    }
    // The real rules are tested with the Worker and with `latih up`.
    if (request.method === "POST" && name === "target") {
      const { url } = JSON.parse(body.toString("utf8")) as { url: string | null };
      if (url !== null && !url.startsWith(kind === "hosted" ? "https://" : "http://")) {
        return json(response, 400, { error: `the address must be a plain ${kind === "hosted" ? "https" : "http"} URL` });
      }
      callbackUrl = url ?? "";
      return json(response, 200, { url });
    }
    if (request.method === "POST" && name === "check" && kind === "hosted") {
      const reason = "the host does not show the session's code at /.well-known/latih-challenge";
      return json(response, 200, { owned: false, reason: callbackUrl ? reason : "no callback address is set" });
    }
    return json(response, 404, { error: "no such route" });
  }

  function file(response: ServerResponse, path: string): void {
    const serve = (name: string, status = 200) =>
      send(response, status, TYPES[extname(name)] ?? "application/octet-stream", readFileSync(join(dist, name)));
    const name = normalize(path === "" ? "index.html" : path);
    if (kind !== "site" && name.startsWith("pay/")) return serve("pay.html");
    try {
      serve(name);
    } catch {
      // As GitHub Pages does.
      if (kind === "site") serve("404.html", 404);
      else send(response, 404, "text/plain", "not found");
    }
  }

  return createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk: Buffer) => chunks.push(chunk));
    request.on("end", () => {
      const url = request.url ?? "/";
      // The hosted sandbox also has its start page at `/`.
      if (kind === "hosted" && !url.startsWith(prefix)) {
        if (request.method === "POST" && url === "/api/sessions") return json(response, 201, { page_url: `${root}/` });
        return file(response, url.split(/[?#]/)[0].slice(1));
      }
      if (!url.startsWith(prefix)) return send(response, 404, "text/plain", "not found");
      const rest = url.slice(prefix.length);
      const path = rest.split(/[?#]/)[0];
      const body = Buffer.concat(chunks);
      if (made && path.startsWith("_latih/")) return control(request, response, path.slice("_latih/".length), body);
      if (made && path.startsWith("v1.0/")) {
        const headers = Object.entries(request.headers).map(([name, value]) => [name, String(value)]);
        const reply = JSON.parse(
          made.sandbox.handle(request.method ?? "", `/${rest}`, JSON.stringify(headers), body, Date.now()),
        ) as { status: number; body: string };
        return json(response, reply.status, reply.body);
      }
      file(response, path);
    });
  }).listen(port, "127.0.0.1");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [dist, port, prefix] = process.argv.slice(2);
  const kind = dist.replace("dist-", "") as Kind;
  stub(at(`../${dist}`), Number(port), prefix, kind);
}
