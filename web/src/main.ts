import "@fontsource-variable/hanken-grotesk/index.css";
import "@fontsource-variable/jetbrains-mono/index.css";
import "@fontsource-variable/newsreader/index.css";
import "./tokens.css";
import "./app.css";
import { payReference, rootOf, type App, type Screen } from "./app.ts";
import logoDark from "./assets/latih-logo-horizontal-dark.svg";
import logo from "./assets/latih-logo-horizontal.svg";
import type { Demo } from "./demo.ts";
import { t, currentLanguage, setLanguage, type Key } from "./i18n.ts";
import { check } from "./screens/check.ts";
import { connect } from "./screens/connect.ts";
import { home } from "./screens/home.ts";
import { library } from "./screens/library.ts";
import { pay } from "./screens/pay.ts";
import { practise } from "./screens/practise.ts";
import { start } from "./screens/start.ts";
import { httpTransport, type Transport } from "./transport.ts";
import { h, icon, segmented } from "./ui.ts";
import { loadWasm } from "./wasm.ts";

/** `site`, `local` or `hosted`: see docs/design.md. */
const SITE = import.meta.env.MODE === "site";
const root = rootOf(location.pathname);
const HOSTED = import.meta.env.MODE === "hosted";
/** The hosted sandbox outside a session: the start page. */
const OUTSIDE = HOSTED && !/\/s\/[^/]+\/$/.test(root);

let demo: Promise<Demo> | null = null;
let http: Transport | null = null;

const app: App = {
  root,
  demo() {
    if (!SITE) return null;
    demo ??= import("./demo.ts")
      .then((m) => m.demo(location.origin + root.replace(/\/$/, "")))
      .catch((error: unknown) => {
        // Asked again at the next try.
        demo = null;
        throw error;
      });
    return demo;
  },
  async transport() {
    if (SITE) return app.demo()!;
    // The request log computes each string to sign with the wasm module.
    await loadWasm();
    return (http ??= httpTransport(root, HOSTED ? () => location.replace("/?ended") : undefined));
  },
};

const SCREENS: Record<string, [Key, Screen]> = OUTSIDE
  ? { start: ["start", start], check: ["checker", check] }
  : {
      ...(SITE ? { home: ["home", home] as [Key, Screen] } : {}),
      practise: ["practise", practise],
      ...(SITE ? { library: ["library", library] as [Key, Screen] } : {}),
      ...(SITE ? {} : { connect: ["connect", connect] as [Key, Screen] }),
      check: ["checker", check],
    };

const theme = () => document.documentElement.dataset.theme === "dark";
document.documentElement.dataset.theme =
  localStorage.getItem("theme") ?? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");

let stop = () => {};
let main: HTMLElement;

function route(): string {
  if (payReference(location.pathname)) return "pay";
  // What follows a second slash belongs to the screen.
  const name = location.hash.replace(/^#\/?/, "").split("/")[0];
  return name in SCREENS ? name : Object.keys(SCREENS)[0];
}

function header(current: string): HTMLElement {
  const dark = h(
    "button",
    {
      type: "button",
      className: "button ghost icon-only",
      onclick: () => {
        document.documentElement.dataset.theme = theme() ? "light" : "dark";
        localStorage.setItem("theme", document.documentElement.dataset.theme);
        dark.setAttribute("aria-pressed", String(theme()));
        dark.replaceChildren(icon(theme() ? "sun" : "moon"));
      },
      attrs: { "aria-label": t("darkTheme"), "aria-pressed": String(theme()), "data-k": "theme" },
    },
    // The icon of the theme the button switches to.
    icon(theme() ? "sun" : "moon"),
  );
  return h(
    "header",
    {},
    // As wide as the content below.
    h("div", { className: "bar" },
    h("a", { className: "brand", href: `${root}#/`, attrs: { "data-app": "" } },
      h("img", { className: "on-light", src: logo, alt: "Latih" }),
      h("img", { className: "on-dark", src: logoDark, alt: "Latih" })),
    h("nav", {}, Object.entries(SCREENS).map(([name, [label]]) =>
      h("a", { href: `${root}#/${name}`, attrs: { "data-app": "", ...(name === current ? { "aria-current": "page" } : {}) } }, t(label)))),
    h("div", { className: "tools" },
      segmented("language", t("language"), [["en", "EN"], ["id", "ID"]], currentLanguage(), (value) => {
        setLanguage(value as "en" | "id");
        render();
        document.querySelector<HTMLElement>(`[data-k="language-${value}"]`)?.focus();
      }),
      dark)),
  );
}

function render(): void {
  stop();
  const current = route();
  const screen = current === "pay" ? pay : SCREENS[current][1];
  document.documentElement.lang = currentLanguage();
  document.title = `${t(current === "pay" ? "approveTitle" : SCREENS[current][0])} · Latih`;
  // A new one each time: an answer that comes late draws into the old one, unseen.
  main = h("main", { id: "main", tabIndex: -1 });
  const skip = h("a", { className: "skip", href: "#main", onclick: (event) => {
    event.preventDefault();
    main.focus();
  } }, t("skip"));
  document.getElementById("app")!.replaceChildren(
    skip,
    header(current),
    // After the header, so that it never lies over it while scrolling.
    h("p", { className: "banner" }, t("banner")),
    main,
    h("footer", {}, h("p", {}, t("unofficial")), h("p", {}, t("licence"))),
  );
  stop = screen(main, app);
}

const toast = h("div", { id: "toast", attrs: { role: "status", "aria-live": "polite" } });
const announcer = h("div", { id: "announcer", className: "sr-only", attrs: { role: "status" } });
document.body.append(toast, announcer);

document.addEventListener("click", (event) => {
  const link = (event.target as Element).closest<HTMLAnchorElement>("a[data-app]");
  // A change of address without a load keeps the demo and its payments.
  if (!link || event.metaKey || event.ctrlKey || event.shiftKey || event.button) return;
  event.preventDefault();
  history.pushState(null, "", link.href);
  render();
  main.focus();
});
addEventListener("popstate", render);

render();
