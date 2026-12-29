/** Small builders. Text from the app always goes in as text, never as HTML. */
import alert from "lucide-static/icons/triangle-alert.svg?raw";
import check from "lucide-static/icons/check.svg?raw";
import copyIcon from "lucide-static/icons/copy.svg?raw";
import inbox from "lucide-static/icons/inbox.svg?raw";
import moon from "lucide-static/icons/moon.svg?raw";
import sun from "lucide-static/icons/sun.svg?raw";
import down from "lucide-static/icons/arrow-down-left.svg?raw";
import up from "lucide-static/icons/arrow-up-right.svg?raw";
import { t } from "./i18n.ts";

const ICONS = { alert, check, copy: copyIcon, inbox, moon, sun, in: down, out: up };

export type Child = Node | string | null | undefined | false;

type Props<K extends keyof HTMLElementTagNameMap> = Partial<
  Omit<HTMLElementTagNameMap[K], "children" | "style" | "list">
> & { attrs?: Record<string, string> };

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props<K> = {},
  ...children: (Child | Child[])[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  const { attrs, ...rest } = props;
  Object.assign(element, rest);
  for (const [name, value] of Object.entries(attrs ?? {})) element.setAttribute(name, value);
  for (const child of children.flat()) if (child || child === "") element.append(child);
  return element;
}

export function icon(name: keyof typeof ICONS): SVGElement {
  // The text is one of the icon files of the build, not data.
  const svg = new DOMParser().parseFromString(ICONS[name], "image/svg+xml").documentElement;
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "icon");
  return document.importNode(svg, true) as Element as SVGElement;
}

/** `data-k` names a control, so that focus survives a redraw. */
export function button(
  key: string,
  label: string,
  onclick: () => void,
  variant: "accent" | "ghost" = "ghost",
  extra: Props<"button"> = {},
): HTMLButtonElement {
  const attrs = { "data-k": key, ...extra.attrs };
  return h("button", { type: "button", className: `button ${variant}`, onclick, ...extra, attrs }, label);
}

export type Tone = "ok" | "warn" | "bad" | "neutral";

export function pill(tone: Tone, label: string): HTMLElement {
  return h("span", { className: `pill ${tone}` }, h("span", { className: "dot", attrs: { "aria-hidden": "true" } }), label);
}

/** No `role="alert"`: a redraw would say it again. `redraw` announces it once. */
export function alertBox(message: string, ...action: Child[]): HTMLElement {
  return h("div", { className: "alert" }, icon("alert"), h("span", {}, message), ...action);
}

let pending: string[] = [];

/** Says `message` to a screen reader, through one region that no redraw touches. */
export function announce(message: string): void {
  const region = document.getElementById("announcer")!;
  if (!pending.length) {
    region.textContent = "";
    // Filled a moment later, so that the same words are said again.
    setTimeout(() => {
      region.textContent = pending.join(" ");
      pending = [];
    }, 50);
  }
  pending.push(message);
}

let shown: ReturnType<typeof setTimeout> | undefined;

/** Says something to a screen reader and shows it for a moment. */
export function toast(message: string): void {
  const region = document.getElementById("toast")!;
  region.textContent = message;
  clearTimeout(shown);
  shown = setTimeout(() => (region.textContent = ""), 4000);
}

export function copyButton(key: string, label: string, text: string, name?: string): HTMLButtonElement {
  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => toast(t("copied")),
      () => toast(t("copyFailed")),
    );
  const made = button(key, label, () => void copy(), "ghost", name ? { attrs: { "aria-label": name } } : {});
  made.prepend(icon("copy"));
  return made;
}

/** A labelled control with an optional hint and error. */
export function field(
  label: string,
  control: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
  hint?: string,
  error?: string,
): HTMLElement {
  control.id ||= `f-${control.getAttribute("data-k")}`;
  const notes: string[] = [];
  const note = (suffix: string, className: string, text: string) => {
    notes.push(`${control.id}-${suffix}`);
    return h("p", { id: `${control.id}-${suffix}`, className }, text);
  };
  const below = [
    hint ? note("hint", "hint", hint) : null,
    error ? note("error", "error", error) : null,
  ];
  if (error) control.setAttribute("aria-invalid", "true");
  if (notes.length) control.setAttribute("aria-describedby", notes.join(" "));
  return h("div", { className: "field" }, h("label", { htmlFor: control.id }, label), control, ...below);
}

export function select(
  key: string,
  options: [value: string, label: string][],
  value: string,
  onchange: (value: string) => void,
): HTMLSelectElement {
  const made = h("select", { attrs: { "data-k": key } }, options.map(([v, label]) => h("option", { value: v }, label)));
  made.value = value;
  made.onchange = () => onchange(made.value);
  return made;
}

/**
 * One choice of a few: one tab stop, arrow keys, Home and End move it. With
 * `panel`, the ID of what the choice changes, these are tabs.
 */
export function segmented(
  key: string,
  label: string,
  options: [value: string, label: string][],
  value: string,
  onchange: (value: string) => void,
  panel?: string,
): HTMLElement {
  return h(
    "div",
    { className: "segmented", attrs: { role: panel ? "tablist" : "radiogroup", "aria-label": label } },
    options.map(([v, text], i) =>
      h(
        "button",
        {
          type: "button",
          tabIndex: v === value ? 0 : -1,
          id: `${key}-${v}`,
          attrs: {
            ...(panel
              ? { role: "tab", "aria-selected": String(v === value), "aria-controls": panel }
              : { role: "radio", "aria-checked": String(v === value) }),
            "data-k": `${key}-${v}`,
          },
          onclick: () => onchange(v),
          onkeydown: (event: KeyboardEvent) => {
            const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
            const end = { Home: 0, End: options.length - 1 }[event.key];
            if (!step && end === undefined) return;
            event.preventDefault();
            const next = options[end ?? (i + step! + options.length) % options.length][0];
            const group = (event.currentTarget as HTMLElement).parentElement!;
            const root = group.parentElement!;
            onchange(next);
            // The group may have been drawn again by now.
            root.ownerDocument.querySelector<HTMLElement>(`[data-k="${key}-${next}"]`)?.focus();
          },
        },
        text,
      ),
    ),
  );
}

/** A box of code or data, which the keyboard can scroll and a reader can name. */
export function code(label: string, key: string, ...content: Child[]): HTMLElement {
  return h("pre", { tabIndex: 0, attrs: { role: "group", "aria-label": label, "data-k": key } }, ...content);
}

/**
 * Draws `parts` in `root`. Focus, open details and scrolled boxes stay where
 * they were, and a new alert is announced.
 */
export function redraw(root: HTMLElement, ...parts: Child[]): void {
  const active = document.activeElement;
  const inside = active !== root && root.contains(active);
  const focused = inside ? active!.getAttribute("data-k") : null;
  const region = inside ? active!.closest("[data-region]")?.getAttribute("data-region") : null;
  const open = new Set([...root.querySelectorAll("details[open]")].map((d) => d.getAttribute("data-d")));
  const alerts = () => [...root.querySelectorAll(".alert span")].map((a) => a.textContent!);
  const known = new Set(alerts());
  const scrolled = [...root.querySelectorAll("pre[data-k]")].map((p) => [p.getAttribute("data-k"), p.scrollTop] as const);
  root.replaceChildren(...parts.filter((p): p is Node | string => !!p));
  for (const details of root.querySelectorAll("details")) {
    if (open.has(details.getAttribute("data-d"))) details.open = true;
  }
  for (const [key, top] of scrolled) {
    const box = top ? root.querySelector(`pre[data-k="${key}"]`) : null;
    if (box) box.scrollTop = top;
  }
  // A screen the user has left says nothing.
  if (root.isConnected) for (const message of alerts()) if (!known.has(message)) announce(message);
  if (!inside) return;
  const same = focused ? root.querySelector<HTMLElement>(`[data-k="${focused}"]`) : null;
  if (same) return same.focus({ preventScroll: true });
  // The control is gone, as after Pay: the heading of its part of the screen.
  const heading =
    (region ? root.querySelector<HTMLElement>(`[data-region="${region}"] :is(h2, h3)`) : null) ??
    document.querySelector<HTMLElement>("h1");
  if (heading) {
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  }
}
