/** The values the developer's app needs, and where its callbacks go. */
import type { Screen } from "../app.ts";
import { moment } from "../format.ts";
import { currentLanguage, said, t, type Key } from "../i18n.ts";
import { tokenForm } from "../token.ts";
import { Locked, type HttpTransport } from "../transport.ts";
import { alertBox, announce, button, code, copyButton, field, h, pill, redraw, type Child } from "../ui.ts";
import { skeleton } from "./practise.ts";

/** Names of `GET /_latih/keys` with a label here; others show their own name. */
const LABELS: Record<string, Key> = {
  client_id: "clientId",
  client_secret: "clientSecret",
  private_key: "privateKey",
  provider_public_key: "providerPublicKey",
};
const SECRET = /secret|private|token/i;
const CHALLENGE = "/.well-known/latih-challenge";

type Keys = Record<string, unknown>;
type Check = { owned: boolean; reason: string | null };

export const connect: Screen = (main, app) => {
  let http: HttpTransport | null = null;
  let keys: Keys | null = null;
  let failed = false;
  let locked = false;
  let address = "";
  let refusal = "";
  let checked: Check | null = null;
  const shown = new Set<string>();

  async function load(): Promise<void> {
    failed = locked = false;
    draw();
    try {
      http = (await app.transport()) as HttpTransport;
      keys = await http.keys();
      address = String(keys.callback_url ?? "");
    } catch (error) {
      locked = error instanceof Locked;
      failed = !locked;
    }
    draw();
  }

  async function save(url: string | null): Promise<void> {
    refusal = "";
    checked = null;
    try {
      await http!.post("target", { url });
      await load();
      announce(url ? `${t("sendingTo")} ${url}` : t("noCallbackAddress"));
    } catch (error) {
      refusal = (error as Error).message;
      draw();
      announce(said(refusal));
      main.querySelector<HTMLElement>('[data-k="address"]')!.focus();
    }
  }

  async function check(): Promise<void> {
    refusal = "";
    checked = null;
    try {
      checked = await http!.post<Check>("check", {});
    } catch (error) {
      checked = { owned: false, reason: (error as Error).message };
    }
    draw();
    announce(`${t(checked.owned ? "owned" : "notOwned")}. ${checked.reason ? said(checked.reason) : ""}`);
  }

  function value(name: string, label: string, text: string): HTMLElement {
    const hidden = SECRET.test(name) && !shown.has(name);
    const toggle = () => {
      if (!shown.delete(name)) shown.add(name);
      draw();
    };
    return h(
      "div",
      { className: "value" },
      h("p", { className: "label" }, label),
      code(label, `pre-${name}`, hidden ? "••••••••••••" : text),
      h(
        "div",
        { className: "actions" },
        SECRET.test(name)
          ? button(`show-${name}`, t(hidden ? "show" : "hide"), toggle, "ghost", { attrs: { "aria-label": `${t(hidden ? "show" : "hide")}: ${label}` } })
          : null,
        copyButton(`copy-${name}`, t("copy"), text, `${t("copy")}: ${label}`),
      ),
    );
  }

  /** The form for the callback address, and for the hosted sandbox the proof. */
  function callbacks(found: Keys): HTMLElement {
    const code = typeof found.challenge_code === "string" ? found.challenge_code : null;
    const saved = String(found.callback_url ?? "");
    const input = h("input", { type: "text", inputMode: "url", spellcheck: false, value: address, attrs: { "data-k": "address" } });
    input.oninput = () => (address = input.value);
    input.onkeydown = (event) => {
      if (event.key === "Enter") void save(address.trim());
    };
    const host = URL.canParse(saved) ? new URL(saved).origin : null;
    return h(
      "section",
      { className: "card", attrs: { "data-region": "callbacks" } },
      h("h2", {}, t("callbackAddress")),
      field(t("callbackInput"), input, t(code ? "addressHosted" : "addressLocal"), said(refusal)),
      h(
        "div",
        { className: "actions" },
        button("save", t("save"), () => void save(address.trim()), "accent"),
        saved ? button("remove", t("remove"), () => void save(null)) : null,
      ),
      h("p", { className: "hint" }, saved ? `${t("sendingTo")} ${saved}` : t("noCallbackAddress")),
      code === null
        ? null
        : [
            h("h2", {}, t("ownership")),
            h("p", {}, t("ownershipHint")),
            value("challenge-url", t("challengeUrl"), `${host ?? "https://<your host>"}${CHALLENGE}`),
            value("challenge", t("challengeCode"), code),
            h("div", { className: "actions" }, button("check-now", t("checkNow"), () => void check())),
            h(
              "div",
              { id: "checked", className: "value" },
              checked
                ? [
                    pill(checked.owned ? "ok" : "bad", t(checked.owned ? "owned" : "notOwned")),
                    checked.reason ? h("p", { className: "finding" }, said(checked.reason)) : null,
                  ]
                : null,
            ),
          ],
    );
  }

  function values(found: Keys): Child[] {
    // The base address has its own row, and the callbacks their own card.
    const { challenge_code: _, session_ends_at, base_url: __, callback_url: ___, callback_signing: ____, ...rest } = found;
    const rows = Object.entries(rest)
      .filter((entry): entry is [string, string] => typeof entry[1] === "string")
      .map(([name, text]) => value(name, LABELS[name] ? t(LABELS[name]) : name, text));
    return [
      rows,
      typeof session_ends_at === "string"
        ? h("p", {}, `${t("sessionEnds")}: ${moment(session_ends_at, currentLanguage())}`)
        : null,
    ].flat();
  }

  function draw(): void {
    redraw(
      main,
      h("h1", {}, t("connect")),
      h("p", {}, t("connectIntro")),
      h(
        "section",
        { className: "card" },
        value("base", t("baseAddress"), location.origin + app.root.replace(/\/$/, "")),
        locked ? tokenForm(async () => (await load(), locked), draw) : null,
        failed ? alertBox(t("loadFailed"), button("retry", t("retry"), () => void load())) : null,
        keys ? values(keys) : failed || locked ? null : skeleton(),
      ),
      keys ? callbacks(keys) : null,
    );
  }

  void load();
  return () => {};
};
