// Each library of this repository against the mock provider's callbacks. A
// library checks the signature only: a wrong amount and a repeat are signed
// rightly, so it must accept them. The example receiver test covers those.
//
// LIBS names the libraries to test. Each needs its own tool: node (a built
// node/), go, java (a JDK), php (PHP, or PHP_DOCKER naming an image), rust
// (the `latih explain` command, which is built on latih-core).

import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { startMock } from "../mock/provider.mjs";
import { call, capture, creates, folder, getToken, latih, root, transaction } from "./helpers.mjs";

const libraries = (process.env.LIBS ?? "node,go,java,php,rust").split(",");
const harness = join(root, "interop/harness");
const faults = { good: "ok", amount: "ok", forged: "refused", body: "refused", path: "refused", oldkey: "refused", noheader: "refused" };

/** Writes cases.tsv in `dir`: every product and fault, RSA and HMAC. */
async function makeCases(t, dir) {
  const cases = [];
  for (const [index, signing] of ["rsa", "hmac"].entries()) {
    const port = 31250 + index;
    await capture(t, port, () => [200, { responseCode: "2007300", accessToken: "interop-token" }]);
    const mock = await startMock({ dir, port: 31205 + index, app: `http://127.0.0.1:${port}`, signing });
    t.after(mock.close);
    const token = await getToken(mock.url, mock.keys);
    for (const product of ["qris", "va", "ewallet", "transfer"]) {
      const request = transaction(mock.keys, ...creates[product](), token);
      const made = (await call(mock.url + request.path, request)).reply;
      const reference = made.virtualAccountData?.virtualAccountNo ?? made.referenceNo;
      for (const [fault, expected] of Object.entries(faults)) {
        const body = JSON.stringify({ reference, fault: fault === "good" ? undefined : fault, send: false });
        const { sent } = (await call(`${mock.url}/_mock/callback`, { headers: {}, body })).reply;
        cases.push({ name: `${signing}-${product}-${fault}`, signing, expected, ...sent });
      }
    }
  }
  const b64 = (text) => Buffer.from(text).toString("base64");
  const lines = cases.map((c) => {
    const headers = Object.entries(c.headers).map(([k, v]) => `${k}: ${v}`).join("\n");
    return [c.name, c.signing, c.path, b64(headers), b64(c.body)].join("\t");
  });
  writeFileSync(join(dir, "cases.tsv"), `${lines.join("\n")}\n`);
  return cases;
}

const parse = (output) => Object.fromEntries(output.trim().split("\n").map((line) => line.split("\t")));
const run = (command, args, options) => execFileSync(command, args, { encoding: "utf8", ...options });

const runners = {
  async node(dir, cases) {
    const { Verifier } = await import(join(root, "node/dist/index.js"));
    const read = (name) => readFileSync(join(dir, name), "utf8").trim();
    const verifiers = {
      rsa: new Verifier({ mode: "rsa", key: read("provider_public.pem") }),
      hmac: new Verifier({ mode: "hmac", key: read("client_secret") }),
    };
    return Object.fromEntries(cases.map((c) => {
      const result = verifiers[c.signing].verify({ method: "POST", path: c.path, headers: c.headers, body: Buffer.from(c.body) });
      return [c.name, result.ok ? "ok" : "refused"];
    }));
  },
  go: (dir) => parse(run("go", ["run", ".", dir], { cwd: join(harness, "go") })),
  java(dir) {
    const source = join(root, "java/src/main/java");
    const files = readdirSync(source, { recursive: true }).filter((f) => f.endsWith(".java") && !f.endsWith("module-info.java"));
    const classes = join(dir, "classes");
    run("javac", ["-d", classes, ...files.map((f) => join(source, f)), join(harness, "java/Harness.java")]);
    return parse(run("java", ["-cp", classes, "Harness", dir]));
  },
  php(dir) {
    const image = process.env.PHP_DOCKER;
    if (!image) return parse(run("php", [join(harness, "php/harness.php"), dir, join(root, "php/src")]));
    return parse(run("docker", ["run", "--rm", "--network", "none", "-v", `${root}:/repo:ro`, "-v", `${dir}:/cases:ro`,
      "--entrypoint", "php", image, "/repo/interop/harness/php/harness.php", "/cases", "/repo/php/src"]));
  },
  rust(dir, cases) {
    return Object.fromEntries(cases.map((c) => {
      const file = join(dir, "request.txt");
      const headers = Object.entries(c.headers).map(([k, v]) => `${k}: ${v}\n`).join("");
      writeFileSync(file, `POST ${c.path}\n${headers}\n${c.body}`);
      const key = c.signing === "rsa"
        ? ["--public-key-file", join(dir, "provider_public.pem")]
        : ["--secret-file", join(dir, "client_secret")];
      const { status } = spawnSync(latih, ["explain", "--request", file, ...key]);
      // 0 the signature is right, 1 wrong, 2 it could not be checked (a header is missing).
      assert.ok([0, 1, 2].includes(status), `latih explain ended with ${status}`);
      return [c.name, status === 0 ? "ok" : "refused"];
    }));
  },
};

test("libraries verify the mock's callbacks", async (t) => {
  const dir = folder(t);
  const cases = await makeCases(t, dir);
  const expected = Object.fromEntries(cases.map((c) => [c.name, c.expected]));
  for (const library of libraries) {
    await t.test(`${library}: ${cases.length} cases`, async () => {
      assert.deepEqual(await runners[library](dir, cases), expected);
    });
  }
});
