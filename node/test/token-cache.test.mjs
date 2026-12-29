import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as tick } from "node:timers/promises";

import { TokenCache } from "latih-snap";

/** A cache whose requests the test answers, and a clock the test moves. */
function setup(t) {
  const clock = { now: 1_000_000 };
  t.mock.method(Date, "now", () => clock.now);
  const calls = [];
  const cache = new TokenCache(
    () => new Promise((resolve, reject) => calls.push({ resolve, reject })),
  );
  const answer = (accessToken, expiresIn = "900") =>
    calls.at(-1).resolve({ accessToken, expiresIn });
  return { clock, calls, cache, answer };
}

test("many callers at once make one request", async (t) => {
  const { calls, cache, answer } = setup(t);
  const waiting = Array.from({ length: 100 }, () => cache.get());
  await tick();
  assert.equal(calls.length, 1);
  answer("a");
  assert.deepEqual(await Promise.all(waiting), Array(100).fill("a"));
  assert.equal(await cache.get(), "a");
  assert.equal(calls.length, 1);
});

test("it refreshes a minute early, or at half of a short life", async (t) => {
  const { clock, calls, cache, answer } = setup(t);
  for (const [token, expiresIn, keptFor] of [
    ["a", "900", 840_000],
    ["b", 20, 10_000],
  ]) {
    const asked = cache.get();
    answer(token, expiresIn);
    assert.equal(await asked, token);
    clock.now += keptFor - 1;
    assert.equal(await cache.get(), token);
    clock.now += 1;
  }
  const next = [cache.get(), cache.get()];
  answer("c");
  assert.deepEqual(await Promise.all(next), ["c", "c"]);
  assert.equal(calls.length, 3);
});

test("a failed request fails its callers, and the next call asks again", async (t) => {
  const { calls, cache, answer } = setup(t);
  const waiting = [cache.get(), cache.get()];
  calls[0].reject(new Error("offline"));
  for (const one of waiting) await assert.rejects(one, /offline/);
  for (const [token, expiresIn] of [["", "900"], [" \t", "900"], ["a", "0"], ["a", "soon"], ["a", "Infinity"], [7, "900"]]) {
    const bad = cache.get();
    answer(token, expiresIn);
    await assert.rejects(bad, { code: "bad-token-response" });
  }
  const last = cache.get();
  answer("b");
  assert.equal(await last, "b");
});

test("forget drops only the refused token", async (t) => {
  const { calls, cache, answer } = setup(t);
  const first = cache.get();
  answer("a");
  await first;
  cache.forget("another");
  assert.equal(await cache.get(), "a");
  assert.equal(calls.length, 1);
  cache.forget("a");
  const second = cache.get();
  answer("b");
  assert.equal(await second, "b");
  assert.equal(calls.length, 2);
});

test("a failed early renewal gives the old token while it lasts", async (t) => {
  const { clock, calls, cache, answer } = setup(t);
  const first = cache.get();
  answer("a");
  await first;
  clock.now += 840_000;
  const early = cache.get();
  calls.at(-1).reject(new Error("offline"));
  assert.equal(await early, "a");
  clock.now += 60_000;
  const late = cache.get();
  calls.at(-1).reject(new Error("offline"));
  await assert.rejects(late, /offline/);
});
