import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { payReference, rootOf } from "../../src/app.ts";
import { chosen, LANGUAGES, steps } from "../../src/guide.ts";
import { hundredths, moment, rupiah, snapAmount } from "../../src/format.ts";
import { dictionaries, messages } from "../../src/i18n.ts";
import { curl, difference, parseRequest, signedParts } from "../../src/request.ts";
import { errorText } from "../../src/transport.ts";

test("money is written as rupiah", () => {
  assert.equal(rupiah(125000000), "Rp\u00a01.250.000");
  assert.equal(rupiah(2500050), "Rp\u00a025.000,50");
  assert.equal(rupiah(0), "Rp\u00a00");
  assert.equal(hundredths("25000.00"), 2500000);
  assert.equal(snapAmount("25.000"), "25000.00");
  assert.equal(snapAmount(" 1.250.000 "), "1250000.00");
  for (const bad of ["", "0", "-5", "12,5", "abc", "99999999999", "25000.00", "1.5", "1.0000", ".500"]) assert.equal(snapAmount(bad), null, bad);
});

test("a time is shown in Jakarta", () => {
  assert.equal(moment("2026-05-23T02:14:05+07:00", "en"), "23 May 2026 · 02:14:05 WIB");
  assert.equal(moment("2026-05-23T02:14:05+07:00", "id"), "23 Mei 2026 · 02:14:05 WIB");
});

test("the root of the app is found under any path", () => {
  assert.equal(rootOf("/"), "/");
  assert.equal(rootOf("/latih/index.html"), "/latih/");
  assert.equal(rootOf("/s/abc/pay/ref1"), "/s/abc/");
  assert.equal(rootOf("/latih/pay/ref1"), "/latih/");
  assert.equal(payReference("/s/abc/pay/ref1"), "ref1");
  assert.equal(payReference("/s/abc/"), null);
});

test("a raw request is read", () => {
  const found = parseRequest("\nPOST https://example.com/a?b=1 HTTP/1.1\r\nX-TIMESTAMP: t\r\n\r\n{\n}\n");
  assert.deepEqual(found, {
    method: "POST",
    path: "/a?b=1",
    origin: "https://example.com",
    headers: [["X-TIMESTAMP", "t"]],
    body: "{\n}",
  });
  assert.equal(parseRequest("hello"), null);
  assert.equal(parseRequest("POST /a\nno colon"), null);
});

test("the headers tell which string is signed", () => {
  assert.equal(signedParts("POST", "/a", [["x-client-key", "c"]]).type, "token");
  const bearer = signedParts("POST", "/a", [["Authorization", "Bearer abc"]]);
  assert.deepEqual(bearer.type === "symmetric" && bearer.access_token, "abc");
  assert.equal(signedParts("POST", "/a", []).type, "asymmetric");
});

test("the difference of two strings is marked", () => {
  assert.deepEqual(difference("POST:/a:x", "POST:/a?p=1:x"), { start: "POST:/a", middle: "", end: ":x" });
  assert.deepEqual(difference("a|b", "a|b"), { start: "a|b", middle: "", end: "" });
  assert.deepEqual(difference("a:b", "a|b"), { start: "a", middle: ":", end: "b" });
});

test("curl text is quoted for a shell", () => {
  assert.equal(
    curl("POST", "http://x/a", [["A", "it's"], ["B", ""]], "{}"),
    `curl --globoff -X 'POST' 'http://x/a' -H 'A: it'\\''s' -H 'B;' --data-raw '{}'`,
  );
});

test("a refusal gives its message", () => {
  assert.equal(errorText('{"error":"no"}'), "no");
  assert.equal(errorText("plain"), "plain");
});

test("both languages are complete", () => {
  assert.deepEqual(Object.keys(dictionaries.id), Object.keys(dictionaries.en));
  for (const [name, text] of Object.entries(dictionaries.id)) assert.ok(text.trim(), name);
});

test("every named signature mistake has an Indonesian text", () => {
  const source = readFileSync(new URL("../../../crates/latih-core/src/explain.rs", import.meta.url), "utf8");
  const display = source.slice(source.indexOf("impl fmt::Display for Explanation"), source.indexOf("/// Checks `signature`"));
  const texts = [...display.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((found) =>
    found[1].replace(/\\\n\s*/g, "").replace(/\\(["\\])/g, "$1"),
  );
  assert.equal(texts.length, 17);
  for (const text of texts) assert.ok(messages[text], text);
});

test("the guide has its seven steps for every language, in both languages", () => {
  const read = (name: string) => steps(readFileSync(new URL(`../../../docs/guides/${name}`, import.meta.url), "utf8"));
  const english = read("library.md");
  assert.equal(english.length, 7);
  assert.deepEqual(read("id/library.md").map((step) => step.common.length), english.map((step) => step.common.length));
  for (const language of LANGUAGES) {
    // Step 2, keys and settings, is the same for all.
    for (const [i, step] of english.entries()) assert.equal((step.by[language]?.length ?? 0) > 0, i !== 1, `${language}, step ${i + 1}`);
    assert(english[2].by[language]![0].file, `${language}: the file name of step 3`);
  }
});

test("a language is read from the address, else the first", () => {
  assert.equal(chosen("#/library/go"), "Go");
  assert.equal(chosen("#/library/PHP"), "PHP");
  for (const hash of ["#/library", "#/library/", "#/library/cobol", "#/library/__proto__"]) assert.equal(chosen(hash), "Node", hash);
});
