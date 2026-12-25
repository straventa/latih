/** `/` of the hosted sandbox: makes a session and opens it. */
import type { Screen } from "../app.ts";
import { t, type Key } from "../i18n.ts";
import { alertBox, button, h, redraw } from "../ui.ts";

const LIMITS: Key[] = ["limitSessions", "limitRequests", "limitCallbacks", "limitChecks", "limitStored"];

export const start: Screen = (main) => {
  // The Worker sends a wrong and an ended session here, and does not say which.
  const gone = new URLSearchParams(location.search).has("ended");
  let busy = false;
  let failure: Key | null = null;

  async function open(): Promise<void> {
    if (busy) return;
    busy = true;
    failure = null;
    draw();
    try {
      const response = await fetch("/api/sessions", { method: "POST", cache: "no-store" });
      if (response.status === 201) return location.assign(((await response.json()) as { page_url: string }).page_url);
      failure = response.status === 429 ? "startBusy" : "startFailed";
    } catch {
      failure = "startFailed";
    }
    busy = false;
    draw();
  }

  function draw(): void {
    redraw(
      main,
      h("h1", {}, t(gone ? "goneTitle" : "startTitle")),
      gone ? h("p", {}, t("goneText")) : null,
      h(
        "section",
        { className: "card" },
        h("p", {}, t("startLead")),
        h("p", {}, t("startLife")),
        failure ? alertBox(t(failure)) : null,
        h("div", { className: "actions" }, // Not `disabled`, which would drop the focus.
          button("start", t("startButton"), () => void open(), "accent", { attrs: { "aria-disabled": String(busy) } })),
      ),
      h("h2", {}, t("startLimits")),
      h("ul", { className: "plain" }, LIMITS.map((key) => h("li", {}, t(key)))),
    );
  }

  draw();
  return () => {};
};
