// Every case in spec/replies.json: the answer that refuses a callback.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { reject } from "latih-snap";

const cases = JSON.parse(readFileSync(new URL("../../spec/replies.json", import.meta.url), "utf8"));
/** Names that differ here from the kebab form of the file. */
const names = { WrongClientId: "wrong-client-id" };
const kebab = (name) => names[name] ?? name.replace(/(?<!^)[A-Z]/g, "-$&").toLowerCase();

test("replies", () => {
  assert.ok(cases.length);
  for (const c of cases) {
    const reply = reject(kebab(c.reason), c.service);
    assert.equal(reply.status, c.status, c.reason);
    assert.equal(JSON.parse(reply.body).responseCode, c.responseCode, c.reason);
  }
});
