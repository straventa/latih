/** `/pay/<reference>`: the simulated wallet approval page. */
import { payReference, type Screen } from "../app.ts";
import { said, t } from "../i18n.ts";
import { live, type Live } from "../live.ts";
import { phone, watcher } from "../phone.ts";
import { tokenForm } from "../token.ts";
import type { Command } from "../types.ts";
import { alertBox, button, h, redraw } from "../ui.ts";
import { skeleton } from "./practise.ts";

export const pay: Screen = (main, app) => {
  const reference = payReference(location.pathname);
  const watch = watcher();
  const state: Live = live(app, draw, (view) => watch(view.payments.filter((p) => p.reference_no === reference)));
  let returnUrl = "";

  async function press(command: Command): Promise<void> {
    const data = (await state.run(command))?.data as { return_url?: unknown } | null | undefined;
    const url = data?.return_url;
    if (typeof url === "string" && /^https?:\/\//.test(url)) returnUrl = url;
    draw();
  }

  function draw(): void {
    const payment = state.view?.payments.find((p) => p.reference_no === reference);
    const pending = !payment || payment.status === "03";
    const heading = pending ? "approveTitle" : payment.status === "00" ? "payApproved" : payment.status === "06" ? "payDeclined" : "payEnded";
    const sent = state.view?.callbacks.filter((c) => c.reference_no === reference).at(-1);
    const told = sent?.outcome === "succeeded" ? "appNotified" : sent?.outcome === "waiting" ? "appWaiting" : "appNotNotified";
    redraw(
      main,
      h("h1", { className: "narrow" }, t(heading)),
      pending ? null : h("p", { className: "narrow" }, t(told)),
      state.commandError ? alertBox(`${t("commandFailed")} ${said(state.commandError)}`) : null,
      state.locked
        ? tokenForm(async () => (await state.refresh(), state.locked), draw)
        : state.loadError ? alertBox(t("loadFailed"), button("retry", t("retry"), () => void state.refresh())) : null,
      !state.view
        ? state.loadError ? null : skeleton()
        : payment
          ? h("section", { className: "card narrow" },
              phone(payment, (command) => void press(command), { typed: "" }, undefined, ["approve", "reject"], false))
          : h("p", {}, t("payPageMissing")),
      returnUrl ? h("p", { className: "narrow" }, h("a", { href: returnUrl, rel: "noreferrer", attrs: { "data-k": "shop" } }, t("backToShop"))) : null,
      h("p", { className: "narrow" }, h("a", { href: `${app.root}#/practise`, attrs: { "data-app": "", "data-k": "back" } }, t("backToPractise"))),
    );
  }

  draw();
  return state.stop;
};
