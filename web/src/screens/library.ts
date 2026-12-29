/** Latih as a library: the steps and code of the guide, in one language at a time. */
import english from "../../../docs/guides/library.md?raw";
import indonesian from "../../../docs/guides/id/library.md?raw";
import type { Screen } from "../app.ts";
import { chosen, LANGUAGES, steps, type Block, type Language } from "../guide.ts";
import { currentLanguage, t, type Key } from "../i18n.ts";
import { code, copyButton, h, redraw, segmented } from "../ui.ts";

const REPOSITORY = "https://github.com/straventa/latih";
/** What each step of the guide does, in its order. */
const ABOUT: Key[] = ["libInstall", "libSettings", "libToken", "libQris", "libCallback", "libTest", "libRun"];
const README: Record<Language, string> = {
  Node: "node",
  Go: "go",
  Java: "java",
  PHP: "php",
  // latih-snap has no page of its own in release 0.2.0; this is what it is built on.
  Rust: "crates/latih-snap",
};

export const library: Screen = (main, app) => {
  // Read here, not at the top: the other builds then leave the guide out.
  const shown = steps(english);
  const titles = { en: shown, id: steps(indonesian) };
  let language = chosen(location.hash);

  function choose(name: string): void {
    language = name as Language;
    history.replaceState(null, "", `${app.root}#/library/${name.toLowerCase()}`);
    draw();
  }

  function sample(block: Block, key: string): HTMLElement {
    const name = block.file ?? t("commands");
    const box = code(name, key, block.code);
    box.classList.add("sample");
    return h(
      "div",
      { className: "value" },
      h(
        "div",
        { className: "file" },
        h("p", { className: "mono" }, name),
        copyButton(`copy-${key}`, t("copy"), block.code, `${t("copy")}: ${name}`),
      ),
      box,
    );
  }

  function draw(): void {
    const local = currentLanguage() === "id";
    const link = `${REPOSITORY}/blob/main/docs/guides/${local ? "id/" : ""}library.md`;
    redraw(
      main,
      h("h1", {}, t("libTitle")),
      h("p", { className: "lead" }, t("libLead")),
      h("p", { className: "note" }, t("libNot")),
      h("p", {}, h("a", { className: "button accent", href: link, attrs: { "data-k": "guide" } }, t("libGuide"))),
      segmented("code", t("libLanguage"), LANGUAGES.map((l) => [l, l]), language, choose, "library-panel"),
      h(
        "div",
        { id: "library-panel", className: "stack", attrs: { role: "tabpanel", "aria-labelledby": `code-${language}` } },
        shown.map((step, i) =>
          h(
            "section",
            { className: "band" },
            h("h2", {}, `${i + 1}. ${titles[currentLanguage()][i].title}`),
            h("p", {}, t(ABOUT[i])),
            [...step.common, ...(step.by[language] ?? [])].map((block, n) => sample(block, `${language}-${i}-${n}`)),
          ),
        ),
        h(
          "p",
          {},
          h("a", { href: `${REPOSITORY}/blob/main/${README[language]}/README.md`, attrs: { "data-k": "readme" } },
            `${t("libReadme")}: ${language}`),
        ),
      ),
    );
  }

  draw();
  return () => {};
};
