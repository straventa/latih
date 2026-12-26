import type { Screen } from "../app.ts";
import type { Demo } from "../demo.ts";
import { moment, rupiah, snapAmount } from "../format.ts";
import { currentLanguage, said, t, type Key } from "../i18n.ts";
import { live, type Live } from "../live.ts";
import { faultKey, outcomePill, reason, timeline } from "../log.ts";
import { facts, PAYS, phone, statusPill, watcher, type PhoneState } from "../phone.ts";
import { tokenForm } from "../token.ts";
import type { Command, Payment, Product, Signing, View } from "../types.ts";
import { alertBox, announce, button, code, field, h, icon, redraw, segmented, select, type Child } from "../ui.ts";

const PRODUCTS: Product[] = ["qris", "va", "debit", "transfer"];

const FAULTS = [
  "bad_signature", "missing_signature", "empty_signature", "tampered_body", "wrong_path",
  "wrong_amount", "not_paid", "duplicate_same_id", "duplicate_new_id", "concurrent",
  "reordered", "dropped", "late", "forged_token",
];

const REPLIES: [string, Key, object | null][] = [
  ["normal", "replyNormal", null],
  ["error500", "replyServerError", { kind: "error", status: 500, case: 0 }],
  ["error401", "replyUnauthorized", { kind: "error", status: 401, case: 0 }],
  ["timeout", "replyTimeout", { kind: "timeout", delay_ms: 10_000 }],
  ["pending", "replyPending", { kind: "pending" }],
];

/** Forged callbacks: a credit after one of these means the check is missing. */
const FORGED = ["bad_signature", "missing_signature", "empty_signature", "tampered_body", "wrong_path", "forged_token"];

/** What the visitor chose; it outlives a change of screen. */
const chosen = {
  product: "qris" as Product,
  reference: "",
  fault: "",
  reply: "normal",
  amount: "25.000",
  partnerServiceId: "12345",
  customerNo: "1000000002",
  phone: { typed: "" } as PhoneState,
};

export const practise: Screen = (main, app) => {
  let demo: Demo | null = null;
  let amountError = "";
  const watch = watcher();
  const credits = (payment: Payment) =>
    demo?.orders().find((o) => o.partner_reference_no === payment.partner_reference_no)?.credits ?? 0;
  const state: Live = live(app, draw, (view) => {
    const clock = main.querySelector("#clock");
    if (clock) clock.textContent = moment(view.now, currentLanguage());
    watch(view.payments, demo ? credits : undefined);
  });
  const wantDemo = () =>
    void app.demo()?.then(
      (made) => {
        demo = made;
        draw();
      },
      // The fetch of the view says it.
      () => {},
    );
  const retry = () => void state.refresh().then(wantDemo);
  wantDemo();
  // The order of the parts differs between one column and two.
  const wide = matchMedia("(min-width: 1024px)");
  const relayout = () => draw();
  wide.addEventListener("change", relayout);

  function press(command: Command): void {
    const fault = "fault" in command && chosen.fault ? { fault: chosen.fault } : {};
    void state.run({ ...command, ...fault });
  }

  function pressPhone(command: Command): void {
    const field = main.querySelector('[data-k="pay-amount"]');
    const bad = command.action === "pay" && field && chosen.phone.typed.trim() && !snapAmount(chosen.phone.typed);
    chosen.phone.error = bad ? t("amountBad") : "";
    if (!bad) return press(command);
    draw();
    announce(t("amountBad"));
    main.querySelector<HTMLElement>('[data-k="pay-amount"]')!.focus();
  }

  async function create(): Promise<void> {
    state.commandError = null;
    amountError = demo && !snapAmount(chosen.amount) ? t("amountBad") : "";
    if (amountError) {
      draw();
      announce(amountError);
      main.querySelector<HTMLElement>('[data-k="amount"]')!.focus();
      return;
    }
    if (!demo) {
      chosen.reference = "";
      await state.run({ type: "sample", product: chosen.product });
      return;
    }
    try {
      chosen.reference = (await demo.create(chosen.product, chosen.amount)) ?? "";
    } catch (error) {
      state.commandError = (error as Error).message;
    }
    await state.refresh();
    draw();
  }

  function choose(product: Product): void {
    Object.assign(chosen, { product, reference: "", phone: { typed: "" } });
    draw();
  }

  function createForm(primary: boolean): HTMLElement {
    const make = button("create", t(demo ? "create" : "createSample"), () => void create(), primary ? "accent" : "ghost");
    if (!demo) return h("div", { className: "actions" }, make);
    const amount = h("input", { type: "text", inputMode: "numeric", value: chosen.amount, attrs: { "data-k": "amount" } });
    amount.oninput = () => (chosen.amount = amount.value);
    amount.onkeydown = (event) => {
      if (event.key === "Enter") void create();
    };
    return h("div", { className: "create" }, field(t("amount"), amount, t("amountHint"), amountError), make);
  }

  function emptyState(): HTMLElement {
    const base = location.origin + app.root.replace(/\/$/, "");
    return h(
      "section",
      { className: "card empty" },
      icon("inbox"),
      h("h2", {}, t("emptyTitle")),
      demo
        ? null
        : [
            h("p", {}, t("emptyHint")),
            facts([[t("baseAddress"), h("span", { className: "mono wrap" }, base)]]),
            code(t("emptyTitle"), "empty-calls", `POST ${base}/v1.0/access-token/b2b\nPOST ${base}${CREATE_PATHS[chosen.product]}`),
            h("p", {}, h("a", { href: `${app.root}#/connect`, attrs: { "data-app": "", "data-k": "to-connect" } }, t("seeConnect"))),
          ],
      createForm(true),
    );
  }

  function inquiryForm(): HTMLElement {
    const input = (key: "partnerServiceId" | "customerNo") => {
      const made = h("input", { type: "text", inputMode: "numeric", value: chosen[key], attrs: { "data-k": key } });
      made.oninput = () => (chosen[key] = made.value);
      return field(t(key), made);
    };
    const ask = () => {
      chosen.reference = "";
      press({
        type: "va",
        action: "inquire",
        // Spaces on the left, to 8 characters.
        partner_service_id: chosen.partnerServiceId.trim().padStart(8, " "),
        customer_no: chosen.customerNo.trim(),
        fault: null,
      });
    };
    return h(
      "section",
      { className: "card", attrs: { "data-region": "inquiry" } },
      h("h2", {}, t("billInquiry")),
      h("p", { className: "hint" }, t("billInquiryHint")),
      h("div", { className: "row" }, input("partnerServiceId"), input("customerNo")),
      button("ask", t("ask"), ask),
    );
  }

  function controls(view: View): HTMLElement {
    const fault = select(
      "fault",
      [["", t("faultNone")], ...FAULTS.map((f): [string, string] => [f, t(faultKey(f))])],
      chosen.fault,
      (value) => (chosen.fault = value),
    );
    const replyNow = view.next_reply ? chosen.reply : "normal";
    const reply = select("reply", REPLIES.map(([v, key]): [string, string] => [v, t(key)]), replyNow, (value) => {
      chosen.reply = value;
      void state.run({ type: "next_reply", reply: REPLIES.find(([v]) => v === value)![2] });
    });
    const clock = (key: Key, seconds: number) =>
      button(key, t(key), () => void state.run({ type: "advance_clock", seconds }));
    return h(
      "section",
      { className: "card test-controls", attrs: { "data-region": "controls" } },
      h("h2", {}, t("controls")),
      field(t("callbackKind"), fault),
      field(t("nextReply"), reply),
      h("p", { className: "label" }, t("clock")),
      h("p", { id: "clock", className: "figure" }, moment(view.now, currentLanguage())),
      h("div", { className: "actions" }, clock("plusMinute", 60), clock("plusHour", 3600), clock("plusDay", 86_400)),
      demo ? shopSwitches(demo) : null,
      h("p", { className: "label" }, t("signing")),
      segmented("signing", t("signing"), [["rsa", "RSA"], ["hmac", "HMAC"]], view.callback_signing, (value) =>
        void state.act((transport) => transport.setSigning(value as Signing)),
      ),
      demo ? null : h("p", { className: "hint" }, t("signingHint")),
      h("div", { className: "actions" }, button("reset", t("reset"), () => void state.run({ type: "reset" }))),
    );
  }

  function shopSwitches(shop: Demo): Child {
    const bug = h("input", { type: "checkbox", checked: shop.buggy, attrs: { "data-k": "buggy", "aria-describedby": "buggy-hint" } });
    bug.onchange = () => {
      shop.setBuggy(bug.checked);
      draw();
    };
    return h(
      "div",
      { className: "switches" },
      h("label", { className: "check" }, bug, t("buggy")),
      h("p", { id: "buggy-hint", className: "hint" }, t("buggyHint")),
    );
  }

  function shopCard(shop: Demo, payment: Payment, view: View): HTMLElement {
    const order = shop.orders().find((o) => o.partner_reference_no === payment.partner_reference_no);
    const count = order?.credits ?? 0;
    const forged = view.callbacks.some(
      (c) => c.fault && FORGED.includes(c.fault) && c.body.includes(payment.partner_reference_no),
    );
    // One alert for every reason: they are never stacked.
    const wrong = [
      count > 1 ? t("creditedTwice") : null,
      count > 0 && forged ? t("creditedForged") : null,
    ].filter((why) => why !== null);
    return h(
      "section",
      { className: "card shop", attrs: { "data-region": "shop" } },
      h("h2", {}, t("shop")),
      order
        ? facts([[t("credits"), h("span", { id: "credits", className: "figure" }, String(count))]])
        : h("p", { className: "hint" }, t("noOrders")),
      wrong.length ? alertBox(wrong.join(" ")) : null,
    );
  }

  function summary(payment: Payment, view: View): HTMLElement {
    const language = currentLanguage();
    const about = (body: string) => body.includes(payment.partner_reference_no) || body.includes(payment.reference_no);
    const sent = view.callbacks.filter((c) => about(c.body)).at(-1);
    return h(
      "section",
      { className: "card seen", attrs: { "data-region": "seen" } },
      h("h2", {}, t("appSees")),
      h("p", { id: "payment-status" }, statusPill(payment.status)),
      sent ? h("p", {}, `${t("latestCallback")}: `, outcomePill(sent)) : null,
      sent && reason(sent) ? h("p", { className: "error" }, reason(sent)) : null,
      facts([
        [t("reference"), h("span", { className: "mono wrap" }, payment.reference_no)],
        ["partnerReferenceNo", h("span", { className: "mono wrap" }, payment.partner_reference_no)],
        [t("amount"), payment.amount === null ? null : h("span", { className: "money" }, rupiah(payment.amount))],
        [t("refundedAmount"), payment.refunded ? h("span", { className: "money" }, rupiah(payment.refunded)) : null],
        [t("paidAt"), payment.paid_at ? moment(payment.paid_at, language) : null],
      ]),
    );
  }

  function picker(payments: Payment[], current: Payment): HTMLElement {
    const options = payments.map((p): [string, string] => [
      p.reference_no,
      `${p.amount === null ? "" : rupiah(p.amount) + " · "}${p.reference_no.slice(0, 8)}`,
    ]);
    return field(t("payment"), select("payment", options, current.reference_no, (value) => {
      chosen.reference = value;
      draw();
    }));
  }

  function content(view: View): Child[] {
    const payments = view.payments.filter((p) => p.product === chosen.product);
    const current = payments.find((p) => p.reference_no === chosen.reference) ?? payments.at(-1);
    const log = h(
      "section",
      { className: "card", attrs: { "data-region": "log" } },
      h("h2", {}, t("log")),
      timeline(view, location.origin + app.root.replace(/\/$/, "")),
    );
    const inquiry = chosen.product === "va" ? inquiryForm() : null;
    // Two columns, or one with the results before the test controls.
    const columns = (left: Child[], results: Child[], tools: Child[]) =>
      wide.matches
        ? h("div", { className: "columns" }, h("div", {}, left, tools), h("div", {}, results, log))
        : h("div", { className: "stack" }, left, results, tools, log);
    if (!current) return [emptyState(), columns([], [], [inquiry, controls(view)])];
    const payPage = current.product === "debit" ? `${app.root}pay/${encodeURIComponent(current.reference_no)}` : undefined;
    const waiting = current.actions.some((a) => PAYS.includes(String(a.action)));
    const customer = h(
      "section",
      { className: "card", attrs: { "data-region": "customer" } },
      h("h2", {}, t("customerSees")),
      payments.length > 1 ? picker(payments, current) : null,
      phone(current, pressPhone, chosen.phone, payPage),
    );
    return [
      createForm(!waiting),
      columns([customer], [summary(current, view), demo ? shopCard(demo, current, view) : null], [inquiry, controls(view)]),
    ];
  }

  function draw(): void {
    const tabs = segmented(
      "product",
      t("product"),
      PRODUCTS.map((p): [string, string] => [p, t(p)]),
      chosen.product,
      (value) => choose(value as Product),
    );
    const loading = !state.view || (!!app.demo() && !demo);
    redraw(
      main,
      h("h1", {}, t("practise")),
      tabs,
      state.commandError ? alertBox(`${t("commandFailed")} ${said(state.commandError)}`) : null,
      state.locked
        ? tokenForm(async () => (await state.refresh(), state.locked), draw)
        : state.loadError
        ? alertBox(t("loadFailed"), button("retry", t("retry"), retry))
        : null,
      loading ? (state.loadError ? null : skeleton()) : h("div", { className: "stack" }, content(state.view!)),
    );
  }

  draw();
  return () => {
    wide.removeEventListener("change", relayout);
    state.stop();
  };
};

const CREATE_PATHS: Record<Product, string> = {
  qris: "/v1.0/qr/qr-mpm-generate",
  va: "/v1.0/transfer-va/create-va",
  debit: "/v1.0/debit/payment-host-to-host",
  transfer: "/v1.0/transfer-intrabank",
};

export function skeleton(): HTMLElement {
  return h(
    "div",
    { className: "skeleton", attrs: { role: "status" } },
    h("span", { className: "sr-only" }, t("loading")),
    h("div", {}),
    h("div", {}),
    h("div", {}),
  );
}
