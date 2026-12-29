/** The public site: the working demo in small, and what Latih is and is not. */
import type { Screen } from "../app.ts";
import type { Demo } from "../demo.ts";
import { t, type Key } from "../i18n.ts";
import { live, type Live } from "../live.ts";
import { faultKey } from "../log.ts";
import { phone, statusPill } from "../phone.ts";
import type { Command } from "../types.ts";
import { alertBox, announce, button, code, h, icon, pill, redraw, type Child } from "../ui.ts";
import { skeleton } from "./practise.ts";

const REPOSITORY = "https://github.com/straventa/latih";
/** The same lines as in README.md; a test compares them. */
const INSTALL = `case "$(uname -sm)" in
  "Darwin arm64") name=macos-arm64 ;;
  "Linux x86_64") name=linux-x86_64 ;;
  "Linux aarch64") name=linux-arm64 ;;
esac
curl -fLO "${REPOSITORY}/releases/download/v0.2.0/latih-v0.2.0-$name.tar.gz"
tar -xzf "latih-v0.2.0-$name.tar.gz" latih
sudo mkdir -p /usr/local/bin && sudo mv latih /usr/local/bin/`;
const INSTALL_CARGO = "cargo install latih --locked";
/** The same lines as in README.md; a test compares them. */
const LIBRARIES = [
  ["Node", "npm install latih-snap"],
  ["PHP", "composer require straventa/latih-snap"],
  ["Go", "go get github.com/straventa/latih/go"],
  ["Java", "io.github.straventa:latih-snap:0.2.0"],
  ["Rust", "cargo add latih-snap --git https://github.com/straventa/latih"],
] as const;
const DOES: Key[] = ["doesQris", "doesVa", "doesDebit", "doesTransfer", "doesFaults"];
const NOT: Key[] = ["notMoney", "notOlder", "notCertified", "notChecked", "notLive"];

export const home: Screen = (main, app) => {
  let demo: Demo | null = null;
  let reference = "";
  let failed = false;
  let stopped = false;
  const state: Live = live(app, draw);

  async function start(): Promise<void> {
    failed = false;
    try {
      demo = await app.demo()!;
      reference = (await demo.create("qris", "25.000")) ?? "";
    } catch {
      failed = true;
    }
    if (!stopped) await state.refresh();
    if (!stopped) draw();
  }

  async function press(command: Command): Promise<void> {
    await state.run(command);
    const made = main.querySelector(".outcome");
    made?.scrollIntoView({ block: "nearest" });
    const result = made?.querySelector(".result")?.textContent;
    if (result) announce(result);
  }

  /** A "paid" callback with a bad signature for a new, unpaid order. */
  async function forge(): Promise<void> {
    reference = (await demo!.create("qris", "25.000")) ?? "";
    await press({ type: "qris", action: "notify", reference_no: reference, fault: "bad_signature" });
  }

  /** What the app got after the customer acted: the status and the callback. */
  function outcome(status: string, credits: number): Child {
    const callback = state.view!.callbacks.at(-1);
    if (!callback || !callback.body.includes(reference)) return null;
    const signature = callback.headers.filter(([name]) => /^x-(timestamp|signature)$/i.test(name));
    const result = callback.fault ? "homeForged" : status === "00" && credits === 1 ? "homeCredited" : "homeNotCredited";
    return h(
      "div",
      { className: "outcome", attrs: { "data-region": "outcome" } },
      h("h3", {}, t("appSees")),
      h("p", { className: "result" }, t(result)),
      callback.fault
        ? h("a", { href: `${app.root}#/practise`, attrs: { "data-app": "", "data-k": "full" } }, t("tryPractise"))
        : button("forge", t("tryForged"), () => void forge()),
      statusPill(status),
      h("p", { className: "mono wrap" }, `POST ${new URL(callback.url).pathname}`),
      pill(callback.outcome === "succeeded" ? "ok" : "bad",
        `${callback.fault ? t(faultKey(callback.fault)) : "Callback"} ${callback.status ?? ""}`),
      code(t("headers"), "home-headers", signature.map(([n, v]) => `${n}: ${v}`).join("\n")),
      h("p", {}, `${t("credits")}: ${credits}`),
    );
  }

  function working(): Child[] | Child {
    const payment = state.view?.payments.find((p) => p.reference_no === reference);
    if (failed || state.loadError) return alertBox(t("loadFailed"), button("retry", t("retry"), () => void start()));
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
          h("p", {}, `${t("heroLibrary")} `,
            h("a", { href: `${app.root}#/library`, attrs: { "data-app": "" } }, t("librariesSee"))),
        ),
        h("div", { className: "card preview" }, [working()].flat()),
        // After the demo on a narrow screen, so that Pay is on the first one.
        h(
          "div",
          {},
          h("p", {}, h("a", { className: "button ghost", href: `${app.root}#/practise`, attrs: { "data-app": "", "data-k": "open" } }, t("tryPractise"))),
          h("ul", { className: "trust" }, (["trustNoAccount", "trustTestKeys", "trustOpen"] as Key[]).map((key) => h("li", {}, icon("check"), t(key)))),
        ),
      ),
      h("section", { className: "band" }, h("h2", {}, t("doesTitle")), list(DOES)),
      h(
        "section",
        { className: "band" },
        h("h2", {}, t("installTitle")),
        h("h3", {}, t("installDownload")),
        h("p", {}, t("installNote")),
        code(t("installTitle"), "install", INSTALL),
        h("h3", {}, t("installCargo")),
        h("p", {}, t("installCargoNote")),
        code(t("installCargo"), "cargo", INSTALL_CARGO),
        h("p", {}, h("a", { href: REPOSITORY, attrs: { "data-k": "source" } }, t("sourceCode"))),
        h("h3", {}, t("installFirst")),
        h("p", {}, t("installThen")),
        code(t("installTitle"), "first", "latih init\nlatih up"),
      ),
      h(
        "section",
        { className: "band" },
        h("h2", {}, t("librariesTitle")),
        h("p", {}, t("librariesNote")),
        LIBRARIES.flatMap(([language, line]) => [h("h3", {}, language), code(language, `library-${language}`, line)]),
        h("p", {}, h("a", { href: `${app.root}#/library`, attrs: { "data-app": "", "data-k": "library" } }, t("librariesSee"))),
      ),
      h("section", { className: "band" }, h("h2", {}, t("notTitle")), list(NOT)),
    );
  }

  draw();
  void start();
  return () => {
    stopped = true;
    state.stop();
  };
};
