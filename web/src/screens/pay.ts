/** `/pay/<reference>`: the simulated wallet approval page. */
import { payReference, type Screen } from "../app.ts";
import { said, t } from "../i18n.ts";
import { live, type Live } from "../live.ts";
import { phone } from "../phone.ts";
import { alertBox, button, h, redraw } from "../ui.ts";
import { skeleton } from "./practise.ts";

export const pay: Screen = (main, app) => {
  const reference = payReference(location.pathname);
  const state: Live = live(app, draw);

  function draw(): void {
    const payment = state.view?.payments.find((p) => p.reference_no === reference);
    redraw(
      main,
      h("h1", {}, t("approveTitle")),
      state.commandError ? alertBox(`${t("commandFailed")} ${said(state.commandError)}`) : null,
      state.loadError ? alertBox(t("loadFailed"), button("retry", t("retry"), () => void state.refresh())) : null,
      !state.view
        ? state.loadError ? null : skeleton()
        : payment
          ? h("section", { className: "card narrow" },
              phone(payment, (command) => void state.run(command), { typed: "" }, undefined, ["pay", "fail"]))
          : h("p", {}, t("payPageMissing")),
      h("p", { className: "narrow" }, h("a", { href: `${app.root}#/practise`, attrs: { "data-app": "", "data-k": "back" } }, t("backToPractise"))),
    );
  }

  draw();
  return state.stop;
};
