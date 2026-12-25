// The hosted sandbox. This file routes requests to sessions and static files,
// and puts the security headers on every reply.

import { randomHex, readStart } from "./bytes";
import type { Env } from "./env";
import { errorReply, type Reply } from "./session";

export { Host } from "./host";
export { Session } from "./session";

/** The same as `max_body` of the simulator's hosted limits. */
const MAX_BODY = 64 * 1024;

const SECURITY_HEADERS = {
  "Content-Security-Policy":
    "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
    "img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
  "Cache-Control": "no-store",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Resource-Policy": "same-origin",
  "Referrer-Policy": "no-referrer",
  "Strict-Transport-Security": "max-age=31536000",
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "X-Robots-Tag": "noindex",
};

function secured(response: Response): Response {
  const out = new Response(response.body, response);
  for (const [name, value] of Object.entries(SECURITY_HEADERS)) out.headers.set(name, value);
  return out;
}

const written = (reply: Reply) => new Response(reply.body, { status: reply.status, headers: reply.headers });
const notFound = () => written(errorReply(404, "not found"));

/** What a visitor is counted as. An IPv6 user has a whole /64, so that is one. */
export function visitor(address: string): string {
  if (!address.includes(":") || address.includes(".")) return address;
  const [head, tail = ""] = address.split("::");
  const start = head ? head.split(":") : [];
  const end = tail ? tail.split(":") : [];
  const zeros = Array<string>(Math.max(0, 8 - start.length - end.length)).fill("0");
  return [...start, ...zeros, ...end].slice(0, 4).join(":");
}

async function createSession(request: Request, env: Env, origin: string): Promise<Response> {
  const from = request.headers.get("Origin");
  if (from !== null && from !== origin) {
    return written(errorReply(403, "requests from another website are refused"));
  }
  const key = visitor(request.headers.get("CF-Connecting-IP") ?? "unknown");
  if (!(await env.NEW_SESSIONS.limit({ key })).success) {
    return written(errorReply(429, "too many new sessions; try again in a minute"));
  }
  const id = randomHex(16);
  const made = await env.SESSIONS.get(env.SESSIONS.idFromName(id)).create(id, origin);
  return Response.json(made, { status: 201 });
}

function file(env: Env, url: URL, path: string): Promise<Response> {
  const name = path === "/" ? "/index.html" : path.startsWith("/pay/") ? "/pay.html" : path;
  return env.ASSETS.fetch(new URL(name, url.origin));
}

async function route(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname === "/api/sessions") {
    return request.method === "POST" ? createSession(request, env, url.origin) : notFound();
  }
  if (!url.pathname.startsWith("/s/")) {
    const reads = request.method === "GET" || request.method === "HEAD";
    return reads ? file(env, url, url.pathname) : notFound();
  }

  // A person who opens a wrong or ended session is sent to the start page, which
  // does not say which of the two it was. Programs get the same 404 for both.
  const opens = request.method === "GET" && (request.headers.get("Accept") ?? "").includes("text/html");
  const gone = () => (opens ? new Response(null, { status: 303, headers: { Location: "/?ended" } }) : notFound());
  const [, id, rest] = /^\/s\/([0-9a-f]{32})(\/.*)?$/.exec(url.pathname) ?? [];
  if (!id) return gone();
  const body = await readStart(request.body, MAX_BODY + 1);
  if (body.length > MAX_BODY) return written(errorReply(413, "the body is too large"));
  // Headers that Cloudflare adds hold the visitor's address.
  const headers = [...request.headers].filter(([name]) => !/^(cf-|x-forwarded-|x-real-ip$|true-client-ip$)/.test(name));
  const reply = await env.SESSIONS.get(env.SESSIONS.idFromName(id)).handle({
    method: request.method,
    path: (rest ?? "/") + url.search,
    headers,
    body,
  });
  if (reply === null) return gone();
  if (reply === "page") {
    // Relative addresses in the page need the slash.
    if (!rest) return new Response(null, { status: 308, headers: { Location: `${url.pathname}/` } });
    return file(env, url, rest);
  }
  if (reply.delayMs > 0) await scheduler.wait(reply.delayMs);
  return written(reply);
}

export default {
  async fetch(request, env) {
    try {
      return secured(await route(request, env));
    } catch {
      // Nothing of the request is logged.
      console.error("a request failed inside the Worker");
      return secured(written(errorReply(500, "internal error")));
    }
  },
} satisfies ExportedHandler<Env>;
