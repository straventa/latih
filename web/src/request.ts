/** Pure work on requests: the signature checker and the request log. */

export type Pasted = {
  method: string;
  path: string;
  /** What came before the path, when a full address was pasted. */
  origin: string;
  headers: [string, string][];
  body: string;
};

/** A raw HTTP request: `POST /path`, headers, an empty line, the body. */
export function parseRequest(text: string): Pasted | null {
  const lines = text.replace(/\r\n/g, "\n").replace(/^\s+/, "").split("\n");
  const first = /^([A-Za-z]+)\s+(\S+)(\s+HTTP\/[\d.]+)?\s*$/.exec(lines[0] ?? "");
  if (!first) return null;
  const [, method, address] = first;
  const full = /^(https?:\/\/[^/]+)(\/.*)?$/.exec(address);
  if (!full && !address.startsWith("/")) return null;
  const headers: [string, string][] = [];
  let at = 1;
  for (; at < lines.length && lines[at].trim() !== ""; at++) {
    const colon = lines[at].indexOf(":");
    if (colon < 1) return null;
    headers.push([lines[at].slice(0, colon).trim(), lines[at].slice(colon + 1).trim()]);
  }
  return {
    method,
    path: full ? full[2] ?? "/" : address,
    origin: full ? full[1] : "",
    headers,
    body: lines.slice(at + 1).join("\n").replace(/\n+$/, ""),
  };
}

export function header(headers: [string, string][], name: string): string | undefined {
  return headers.find(([n]) => n.toLowerCase() === name.toLowerCase())?.[1];
}

/** What is signed, in the form the wasm module takes. */
export type Signed = { timestamp: string } & (
  | { type: "token"; client_id: string }
  | { type: "symmetric"; method: string; path: string; access_token: string }
  | { type: "asymmetric"; method: string; path: string }
);

/** Which of the three SNAP forms a request uses, told by its headers. */
export function signedParts(method: string, path: string, headers: [string, string][]): Signed {
  const timestamp = header(headers, "X-TIMESTAMP") ?? "";
  const client = header(headers, "X-CLIENT-KEY");
  if (client !== undefined) return { type: "token", timestamp, client_id: client };
  const authorization = header(headers, "Authorization");
  if (authorization === undefined) return { type: "asymmetric", timestamp, method, path };
  const access_token = authorization.replace(/^Bearer\s+/i, "");
  return { type: "symmetric", timestamp, method, path, access_token };
}

/** The part two strings share at the start and at the end, and the rest. */
export function difference(wrong: string, right: string): { start: string; middle: string; end: string } {
  let a = 0;
  while (a < wrong.length && wrong[a] === right[a]) a++;
  let b = 0;
  while (b < wrong.length - a && b < right.length - a && wrong[wrong.length - 1 - b] === right[right.length - 1 - b]) b++;
  return { start: wrong.slice(0, a), middle: wrong.slice(a, wrong.length - b), end: wrong.slice(wrong.length - b) };
}

function quote(text: string): string {
  return `'${text.replace(/'/g, "'\\''")}'`;
}

/** A `curl` command for a POSIX shell that sends this request. */
export function curl(method: string, url: string, headers: [string, string][], body: string): string {
  const parts = [`curl --globoff -X ${quote(method)} ${quote(url)}`];
  for (const [name, value] of headers) parts.push(`-H ${quote(value ? `${name}: ${value}` : `${name};`)}`);
  parts.push(`--data-raw ${quote(body)}`);
  return parts.join(" ");
}
