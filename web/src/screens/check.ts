/** The signature checker. It works in the page and stores nothing. */
import type { Screen } from "../app.ts";
import { said, t } from "../i18n.ts";
import { difference, header, parseRequest, signedParts } from "../request.ts";
import { alertBox, announce, button, code, field, h, pill, redraw } from "../ui.ts";
import { loadWasm } from "../wasm.ts";
import { explain, stringToSign } from "../wasm/latih_wasm.js";
import { skeleton } from "./practise.ts";

type Result = { valid: boolean; message: string; signed: string | null; expected: string };

const EXAMPLE_SECRET = "latih-example-secret";

/** A request whose query was left out of the signed path. */
async function example(): Promise<string> {
  const body = '{"originalReferenceNo":"abc123","serviceCode":"47"}';
  const token = "example-token";
  const timestamp = "2026-12-25T10:00:00+07:00";
  const string = stringToSign(
    JSON.stringify({ type: "symmetric", method: "POST", path: "/v1.0/qr/qr-mpm-query", access_token: token, timestamp }),
    new TextEncoder().encode(body),
  );
  const bytes = new TextEncoder();
  const key = await crypto.subtle.importKey("raw", bytes.encode(EXAMPLE_SECRET), { name: "HMAC", hash: "SHA-512" }, false, ["sign"]);
  const signed = new Uint8Array(await crypto.subtle.sign("HMAC", key, bytes.encode(string)));
  return [
    "POST /v1.0/qr/qr-mpm-query?page=1",
    `Authorization: Bearer ${token}`,
    `X-TIMESTAMP: ${timestamp}`,
    `X-SIGNATURE: ${btoa(String.fromCharCode(...signed))}`,
    "",
    body,
  ].join("\n");
}

export const check: Screen = (main) => {
  let request = "";
  let base = "";
  // Never kept: the field is emptied by the redraw after a check.
  let key = "";
  let requestError = "";
  let keyError = "";
  let failure = "";
  let result: Result | null = null;
  let ready = false;
  let loadFailed = false;

  function run(): void {
    result = null;
    failure = requestError = keyError = "";
    const pasted = parseRequest(request);
    if (!pasted) requestError = t("requestBad");
    else if (!header(pasted.headers, "X-SIGNATURE") || !header(pasted.headers, "X-TIMESTAMP")) requestError = t("needSignature");
    // Cleared on every path; this copy lives for one check.
    const used = key.trim();
    key = "";
    if (!used) keyError = t("needKey");
    if (pasted && !requestError && !keyError) {
      const parts = signedParts(pasted.method, pasted.path, pasted.headers);
      const body = new TextEncoder().encode(pasted.body);
      const input = { ...parts, signature: header(pasted.headers, "X-SIGNATURE"), key: used, base_url: base.trim() || pasted.origin || null };
      try {
        const found = JSON.parse(explain(JSON.stringify(input), body)) as Omit<Result, "expected">;
        let expected = "";
        try {
          expected = stringToSign(JSON.stringify(parts), body);
        } catch {
          // A body that ends inside a string has no string to sign.
        }
        result = { ...found, expected };
      } catch (error) {
        failure = (error as Error).message;
      }
    }
    draw();
    const invalid = requestError ? "request" : keyError ? "key" : null;
    if (invalid) main.querySelector<HTMLElement>(`[data-k="${invalid}"]`)!.focus();
    // TypeScript does not follow the assignment above.
    const found = result as Result | null;
    if (found) announce(found.valid ? t("valid") : `${t("invalid")}: ${said(found.message)}`);
  }

  /** Says in words where the two strings differ, which `<mark>` alone does not. */
  function where(expected: string, signed: string): HTMLElement | null {
    if (expected === signed) return null;
    const one = difference(expected, signed);
    const quoted = (text: string) => (text ? `"${text}"` : t("nothing"));
    const after = quoted(one.start.slice(-24));
    const right = quoted(one.middle);
    const wrong = quoted(difference(signed, expected).middle);
    return h("p", { id: "difference" }, `${t("differsAfter")} ${after}: ${t("correctHas")} ${right}, ${t("signedHas")} ${wrong}`);
  }

  function shown(found: Result): HTMLElement {
    /** A string to sign, with what differs from `other` marked. */
    const marked = (id: string, label: string, text: string, other: string | null) => {
      const { start, middle, end } = other ? difference(text, other) : { start: text, middle: "", end: "" };
      return [
        h("h3", {}, label),
        Object.assign(code(label, id, start, middle ? h("mark", {}, middle) : null, end), { id }),
      ];
    };
    return h(
      "section",
      { className: "card", id: "result" },
      h("h2", {}, t("result")),
      pill(found.valid ? "ok" : "bad", t(found.valid ? "valid" : "invalid")),
      found.valid ? null : h("p", { className: "finding" }, said(found.message)),
      found.expected ? marked("expected", t("expectedString"), found.expected, found.signed) : null,
      found.signed ? marked("signed", t("signedString"), found.signed, found.expected) : null,
      found.signed && found.expected ? where(found.expected, found.signed) : null,
    );
  }

  function draw(): void {
    const text = h("textarea", { rows: 12, spellcheck: false, value: request, attrs: { "data-k": "request", "aria-required": "true" } });
    text.oninput = () => (request = text.value);
    const secret = h("textarea", { rows: 3, spellcheck: false, autocomplete: "off", value: key, attrs: { "data-k": "key", "aria-required": "true" } });
    secret.oninput = () => {
      key = secret.value;
      if (!key.includes("PRIVATE KEY")) return;
      key = secret.value = "";
      keyError = t("privateKeyRefused");
      draw();
      announce(keyError);
    };
    const address = h("input", { type: "text", value: base, attrs: { "data-k": "base" } });
    address.oninput = () => (base = address.value);
    const loadExample = async () => {
      request = await example();
      key = EXAMPLE_SECRET;
      draw();
    };
    redraw(
      main,
      h("h1", {}, t("checker")),
      h("p", {}, t("checkerIntro")),
      h("p", { className: "note" }, t("checkerSafety")),
      !ready
        ? loadFailed
          ? alertBox(t("moduleFailed"), button("retry", t("retry"), load))
          : skeleton()
        : h(
            "section",
            { className: "card" },
            failure ? alertBox(said(failure)) : null,
            field(t("request"), text, t("requestHint"), requestError),
            field(t("key"), secret, t("keyHint"), keyError),
            field(t("baseUrl"), address, t("baseUrlHint")),
            h("div", { className: "actions" }, button("check", t("check"), run, "accent"), button("example", t("example"), () => void loadExample())),
          ),
      result ? shown(result) : null,
    );
  }

  function load(): void {
    loadFailed = false;
    draw();
    void loadWasm().then(
      () => {
        ready = true;
        draw();
      },
      () => {
        loadFailed = true;
        draw();
      },
    );
  }

  load();
  return () => {
    key = "";
  };
};
