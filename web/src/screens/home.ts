/** The public site: the working demo in small, and what Latih is and is not. */
import type { Screen } from "../app.ts";
import type { Demo } from "../demo.ts";
import { t, type Key } from "../i18n.ts";
import { live, type Live } from "../live.ts";
import { faultKey } from "../log.ts";
import { phone, statusPill } from "../phone.ts";
import type { Command } from "../types.ts";
import { alertBox, h, icon, pill, redraw, type Child } from "../ui.ts";
import { skeleton } from "./practise.ts";

const DOES: Key[] = ["doesQris", "doesVa", "doesDebit", "doesTransfer", "doesFaults"];
const NOT: Key[] = ["notMoney", "notCertified", "notChecked", "notLive"];

export const home: Screen = (main, app) => {
  let demo: Demo | null = null;
  let reference = "";
  let failed = false;
  let stopped = false;
  const state: Live = live(app, draw);
  void app.demo()!.then(async (made) => {
    demo = made;
    try {
      reference = (await made.create("qris", "25.000")) ?? "";
    } catch {
      failed = true;
    }
    if (!stopped) await state.refresh();
    if (!stopped) draw();
  });

  async function press(command: Command): Promise<void> {
    await state.run(command);
    main.querySelector(".outcome")?.scrollIntoView({ block: "nearest" });
  }

  /** What the app got after the customer acted: the status and the callback. */
  function outcome(status: string, credits: number): Child {
    const callback = state.view!.callbacks.at(-1);
    if (!callback) return null;
    const signature = callback.headers.filter(([name]) => /^x-(timestamp|signature)$/i.test(name));
    return h(
      "div",
      { className: "outcome", attrs: { "aria-live": "polite" } },
      h("h3", {}, t("appSees")),
      statusPill(status),
      h("p", { className: "mono wrap" }, `POST ${new URL(callback.url).pathname}`),
      pill(callback.outcome === "succeeded" ? "ok" : "bad",
        `${callback.fault ? t(faultKey(callback.fault)) : "Callback"} ${callback.status ?? ""}`),
      h("pre", { tabIndex: 0, attrs: { "aria-label": t("headers") } }, signature.map(([n, v]) => `${n}: ${v}`).join("\n")),
      h("p", {}, `${t("credits")}: ${credits}`),
    );
  }

  function working(): Child[] | Child {
    const payment = state.view?.payments.find((p) => p.reference_no === reference);
    if (failed || state.loadError) return alertBox(t("loadFailed"));
    if (!payment || !demo) return skeleton();
    const credits = demo.orders().find((o) => o.partner_reference_no === payment.partner_reference_no)?.credits ?? 0;
    return [
      phone(payment, (command) => void press(command), { typed: "" }, undefined, ["pay", "fail"]),
      outcome(payment.status, credits),
    ];
  }

  const list = (keys: Key[]) => h("ul", { className: "plain" }, keys.map((key) => h("li", {}, t(key))));

  function draw(): void {
    redraw(
      main,
      h(
        "section",
        { className: "hero" },
        h(
          "div",
          {},
          h("h1", {}, t("heroTitle")),
          h("p", { className: "lead" }, t("heroLead")),
          h("p", {}, h("a", { className: "button ghost", href: `${app.root}#/practise`, attrs: { "data-app": "", "data-k": "open" } }, t("tryPractise"))),
          h("ul", { className: "trust" }, (["trustNoAccount", "trustTestKeys", "trustOpen"] as Key[]).map((key) => h("li", {}, icon("check"), t(key)))),
        ),
        h("div", { className: "card preview" }, [working()].flat()),
      ),
      h("section", { className: "band" }, h("h2", {}, t("doesTitle")), list(DOES)),
      h(
        "section",
        { className: "band" },
        h("h2", {}, t("installTitle")),
        h("p", {}, t("installNote")),
        h("pre", { tabIndex: 0 }, "cargo install --path crates/latih"),
        h("p", {}, t("installThen")),
        h("pre", { tabIndex: 0 }, "latih up"),
      ),
      h("section", { className: "band" }, h("h2", {}, t("notTitle")), list(NOT)),
    );
  }

  draw();
  return () => {
    stopped = true;
    state.stop();
  };
};
