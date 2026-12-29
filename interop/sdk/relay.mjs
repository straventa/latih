// Runs in a container that has no network. The SDKs call this server on
// 127.0.0.1; it hands each request to the host through files in /bridge and
// answers with what the host writes back. Nothing can reach a real provider.

import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createTlsServer } from "node:https";

let count = 0;

async function relay(request, response) {
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const name = String((count += 1)).padStart(4, "0");
  const { method, url: path, headers } = request;
  const body = Buffer.concat(chunks).toString("base64");
  writeFileSync(`/bridge/requests/${name}.tmp`, JSON.stringify({ method, path, headers, body }));
  renameSync(`/bridge/requests/${name}.tmp`, `/bridge/requests/${name}.json`);
  const answer = `/bridge/responses/${name}.json`;
  for (let i = 0; i < 500 && !existsSync(answer); i += 1) await new Promise((done) => setTimeout(done, 20));
  const { status, text } = JSON.parse(readFileSync(answer, "utf8"));
  response.writeHead(status, { "Content-Type": "application/json" }).end(text);
}

createServer(relay).listen(41280, "127.0.0.1");
// The PHP SDK of Midtrans has a fixed https host. It is mapped to 127.0.0.1
// here, with a certificate made for this run that PHP is told to trust.
const tls = { key: readFileSync("/bridge/tls.key"), cert: readFileSync("/bridge/tls.crt") };
createTlsServer(tls, relay).listen(443, "127.0.0.1", () => writeFileSync("/bridge/ready", ""));
