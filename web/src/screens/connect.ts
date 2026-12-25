/** The values the developer's app needs. */
import type { Screen } from "../app.ts";
import { moment } from "../format.ts";
import { currentLanguage, t, type Key } from "../i18n.ts";
import { tokenForm } from "../token.ts";
import { Locked } from "../transport.ts";
import { alertBox, button, copyButton, h, redraw, type Child } from "../ui.ts";
import { skeleton } from "./practise.ts";

/** Names of `GET /_latih/keys` with a label here; others show their own name. */
const LABELS: Record<string, Key> = {
  client_id: "clientId",
  client_secret: "clientSecret",
  private_key: "privateKey",
  provider_public_key: "providerPublicKey",
  callback_url: "callbackAddress",
};
const SECRET = /secret|private|token/i;

export const connect: Screen = (main, app) => {
  let keys: Record<string, unknown> | null = null;
  let failed = false;
  let locked = false;
  const shown = new Set<string>();

  async function load(): Promise<void> {
    failed = locked = false;
    draw();
    try {
      keys = await (await app.transport()).keys();
    } catch (error) {
      locked = error instanceof Locked;
      failed = !locked;
    }
    draw();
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
      h("pre", { tabIndex: 0, attrs: { "aria-label": label } }, hidden ? "••••••••••••" : text),
      h(
        "div",
        { className: "actions" },
        SECRET.test(name)
          ? button(`show-${name}`, t(hidden ? "show" : "hide"), toggle, "ghost", { attrs: { "aria-label": `${t(hidden ? "show" : "hide")}: ${label}` } })
          : null,
        copyButton(`copy-${name}`, t("copy"), text),
      ),
    );
  }

  function values(found: Record<string, unknown>): Child[] {
    // The base address has its own row above.
    const { challenge_code, session_ends_at, base_url: _, ...rest } = found;
    const rows = Object.entries(rest)
      .filter((entry): entry is [string, string] => typeof entry[1] === "string")
      .map(([name, text]) => value(name, LABELS[name] ? t(LABELS[name]) : name, text));
    return [
      rows,
      "callback_url" in rest && !rest.callback_url ? h("p", { className: "hint" }, t("noCallbackAddress")) : null,
      typeof challenge_code === "string"
        ? [h("h2", {}, t("ownership")), h("p", {}, t("ownershipHint")), value("challenge", t("challengeCode"), challenge_code)]
        : null,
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
        locked ? tokenForm(() => void load()) : null,
        failed ? alertBox(t("loadFailed"), button("retry", t("retry"), () => void load())) : null,
        keys ? values(keys) : failed || locked ? null : skeleton(),
      ),
    );
  }

  void load();
  return () => {};
};
