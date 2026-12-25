/** Every request and callback, in time order. */
import { moment } from "./format.ts";
import { currentLanguage, said, t, type Key } from "./i18n.ts";
import { curl, signedParts } from "./request.ts";
import type { CallbackEntry, RequestEntry, View } from "./types.ts";
import { code, copyButton, h, icon, pill, type Child, type Tone } from "./ui.ts";
import { stringToSign } from "./wasm/latih_wasm.js";

const OUTCOMES: Record<CallbackEntry["outcome"], [Tone, Key]> = {
  waiting: ["warn", "waiting"],
  succeeded: ["ok", "delivered"],
  failed: ["bad", "failed"],
  dropped: ["neutral", "dropped"],
  not_sent: ["neutral", "notSent"],
};

export const faultKey = (fault: string): Key =>
  `fault${fault.replace(/(^|_)(\w)/g, (_, __, letter: string) => letter.toUpperCase())}` as Key;

/** `null` when the logged request cannot be signed, as with a cut body. */
function signedString(method: string, path: string, headers: [string, string][], body: string): string | null {
  try {
    return stringToSign(JSON.stringify(signedParts(method, path, headers)), new TextEncoder().encode(body));
  } catch {
    return null;
  }
}

function block(id: string, label: Key, text: string, note?: Key): Child[] {
  return [
    h("h4", {}, t(label)),
    code(t(label), `${label}-${id}`, text),
    note ? h("p", { className: "hint" }, t(note)) : null,
  ];
}

type Item = {
  id: string;
  at: string;
  toApp: boolean;
  method: string;
  address: string;
  path: string;
  headers: [string, string][];
  body: string;
  badge: HTMLElement;
  notes: Child[];
  answer: string;
  curl: string | null;
};

function fromRequest(entry: RequestEntry, base: string, index: number): Item {
  return {
    id: `r-${entry.at}-${entry.path}-${index}`,
    at: entry.at,
    toApp: false,
    method: entry.method,
    address: entry.path,
    path: entry.path,
    headers: entry.headers,
    body: entry.body,
    badge: pill(entry.status < 300 ? "ok" : "bad", String(entry.status)),
    notes: [entry.mistake ? h("p", { className: "error" }, said(entry.mistake)) : null],
    answer: entry.reply,
    curl: curl(entry.method, base + entry.path, entry.headers, entry.body),
  };
}

/** Why a callback got no answer from the app, or "" if it got one or waits. */
export function reason(entry: CallbackEntry): string {
  const unanswered = entry.outcome !== "waiting" && entry.outcome !== "succeeded" && entry.status === null;
  return unanswered ? said(entry.answer) : "";
}

/** The outcome of a callback, with the status the app answered. */
export function outcomePill(entry: CallbackEntry): HTMLElement {
  const [tone, key] = OUTCOMES[entry.outcome];
  return pill(tone, entry.status ? `${t(key)} ${entry.status}` : t(key));
}

function fromCallback(entry: CallbackEntry): Item {
  let path = entry.url;
  try {
    const url = new URL(entry.url);
    path = url.pathname + url.search;
  } catch {
    // No callback address: the URL is only the path.
  }
  return {
    id: `c-${entry.id}-${entry.attempt}`,
    at: entry.at,
    toApp: true,
    method: "POST",
    address: entry.url,
    path,
    headers: entry.headers,
    body: entry.body,
    badge: outcomePill(entry),
    notes: [
      entry.fault ? h("p", { className: "tag" }, t(faultKey(entry.fault))) : null,
      entry.attempt > 1 ? h("p", { className: "hint" }, `${t("attempt")} ${entry.attempt}`) : null,
      entry.next_retry_at
        ? h("p", { className: "hint" }, `${t("nextRetry")} ${moment(entry.next_retry_at, currentLanguage())}`)
        : null,
      reason(entry) ? h("p", { className: "error" }, reason(entry)) : null,
    ],
    answer: entry.answer,
    curl: entry.curl,
  };
}

function row(item: Item): HTMLElement {
  const signed = signedString(item.method, item.path, item.headers, item.body);
  return h(
    "li",
    {},
    h(
      "details",
      { attrs: { "data-d": item.id } },
      h(
        "summary",
        { attrs: { "data-k": item.id } },
        icon(item.toApp ? "out" : "in"),
        h("span", { className: "entry-title" },
          h("span", { className: "label" }, t(item.toApp ? "toApp" : "fromApp")),
          h("span", { className: "mono wrap" }, `${item.method} ${item.path}`),
        ),
        item.badge,
      ),
      h("p", { className: "hint" }, moment(item.at, currentLanguage())),
      item.toApp ? h("p", { className: "mono wrap" }, item.address) : null,
      item.notes,
      block(item.id, "headers", item.headers.map(([n, v]) => `${n}: ${v}`).join("\n")),
      block(item.id, "body", item.body || t("noBody")),
      signed === null ? null : block(item.id, "stringToSign", signed, "stringNote"),
      block(item.id, "answer", item.answer),
      item.curl ? copyButton(`curl-${item.id}`, t("copyCurl"), item.curl) : null,
    ),
  );
}

/** `base` is the address the app's requests went to, without a final `/`. */
export function timeline(view: View, base: string): HTMLElement {
  const items = [
    ...view.requests.map((entry, i) => fromRequest(entry, base, i)),
    ...view.callbacks.map(fromCallback),
  ].sort((a, b) => a.at.localeCompare(b.at));
  if (!items.length) return h("p", { className: "hint" }, t("logEmpty"));
  return h("ol", { className: "log" }, items.map(row));
}
