/** The payment as the customer sees it, on a simulated phone. */
import { hundredths, moment, rupiah, snapAmount } from "./format.ts";
import { currentLanguage, t, type Key } from "./i18n.ts";
import { qrImage } from "./qr.ts";
import type { Command, Payment } from "./types.ts";
import { announce, button, field, h, pill, type Child, type Tone } from "./ui.ts";

const STATUS: Record<string, [Tone, Key]> = {
  "00": ["ok", "success"],
  "01": ["warn", "initiated"],
  "02": ["warn", "pending"],
  "03": ["warn", "pending"],
  "04": ["neutral", "refunded"],
  "05": ["neutral", "cancelled"],
  "06": ["bad", "failed"],
  "08": ["neutral", "expired"],
  "09": ["neutral", "rejected"],
};

export function statusPill(status: string): HTMLElement {
  const [tone, key] = STATUS[status] ?? ["neutral", "pending"];
  return pill(tone, t(key));
}

/**
 * Announces each later change of a payment's status, and of the times the demo
 * shop credited it. The first call only remembers.
 */
export function watcher(): (payments: Payment[], credits?: (payment: Payment) => number) => void {
  let seen: Map<string, string> | null = null;
  return (payments, credits) => {
    const now = new Map<string, string>();
    for (const payment of payments) {
      const count = credits?.(payment) ?? 0;
      const value = `${payment.status} ${count}`;
      now.set(payment.reference_no, value);
      const before = seen?.get(payment.reference_no);
      // A new payment that is still pending has nothing to tell.
      if (!seen || before === value || (before === undefined && payment.status === "03")) continue;
      const [, key] = STATUS[payment.status] ?? ["neutral", "pending"];
      const amount = payment.amount === null ? "" : ` ${rupiah(payment.amount)}`;
      announce(`${t("payment")}${amount}: ${t(key as Key)}.${credits ? ` ${t("credits")}: ${count}.` : ""}`);
    }
    seen = now;
  };
}

const ACTIONS: Record<string, Key> = { complete: "complete", pay: "pay", approve: "approve", reject: "reject", fail: "fail", expire: "expire", refund: "refund", notify: "notify" };

/** The actions that settle a payment: the one accent button of a screen. */
export const PAYS = ["pay", "approve", "complete"];

export type Press = (command: Command) => void;

/** `typed` holds the amount typed for a payment of any amount. */
export type PhoneState = { typed: string; error?: string };

/** The buttons of the actions the simulator allows on this payment now. */
function actions(payment: Payment, press: Press, state: PhoneState, only?: string[]): HTMLElement {
  return h(
    "div",
    { className: "actions" },
    payment.actions.map((command) => {
      const action = String(command.action);
      const key = ACTIONS[action];
      if (!key || (only && !only.includes(action))) return null;
      const send = () => {
        const amount = action === "pay" ? snapAmount(state.typed) : null;
        press(amount ? { ...command, amount } : command);
      };
      return button(`act-${action}`, t(key), send, PAYS.includes(action) ? "accent" : "ghost", {
        // The second click of a double click would press what takes the place of
        // this button, such as Refund after Approve.
        onclick: (event) => {
          if (event.detail < 2) send();
        },
      });
    }),
  );
}

export function facts(rows: [string, Child][]): HTMLElement {
  return h(
    "dl",
    { className: "facts" },
    rows.filter(([, value]) => value).map(([name, value]) => h("div", {}, h("dt", {}, name), h("dd", {}, value))),
  );
}

const money = (amount: number | null): HTMLElement | null =>
  amount === null ? null : h("p", { className: "money big" }, rupiah(amount));

function qris(payment: Payment): Child[] {
  const content = String(payment.details.qr_content ?? "");
  const pending = payment.status === "03";
  return [
    h("h3", {}, t("scanToPay")),
    money(payment.amount),
    pending ? qrImage(content, t("qrLabel")) : statusPill(payment.status),
    pending ? h("p", { className: "mono wrap" }, content) : null,
    h("p", { className: "hint" }, t("testQr")),
  ];
}

function virtualAccount(payment: Payment, state: PhoneState): Child[] {
  const details = payment.details as {
    virtual_account_no?: string;
    name?: string;
    trx_type?: string | null;
    paid_amount?: string;
    bill_details?: { billName?: string; billAmount?: { value?: string } }[] | null;
  };
  const paid = hundredths(details.paid_amount ?? "0");
  const anyAmount = details.trx_type !== "C" && payment.actions.some((a) => a.action === "pay");
  const typed = h("input", {
    type: "text",
    inputMode: "numeric",
    value: state.typed,
    attrs: { "data-k": "pay-amount" },
  });
  typed.oninput = () => (state.typed = typed.value);
  return [
    h("h3", {}, t("vaNumber")),
    h("p", { className: "account" }, (details.virtual_account_no ?? "").trim()),
    money(payment.amount),
    facts([
      [t("vaName"), details.name],
      [t("paidSoFar"), paid ? h("span", { className: "money" }, rupiah(paid)) : null],
    ]),
    details.bill_details?.length
      ? facts(
          details.bill_details.map((bill) => [
            bill.billName ?? t("bill"),
            h("span", { className: "money" }, bill.billAmount?.value ? rupiah(hundredths(bill.billAmount.value)) : ""),
          ]),
        )
      : null,
    statusPill(payment.status),
    anyAmount ? field(t("payAmount"), typed, t("payAmountHint"), state.error) : null,
  ];
}

function approval(payment: Payment, titled: boolean): Child[] {
  return [titled ? h("h3", {}, t("approveTitle")) : null, h("p", {}, t("merchant")), money(payment.amount), statusPill(payment.status)];
}

function transfer(payment: Payment): Child[] {
  const details = payment.details as {
    source_account_no?: string;
    beneficiary_account_no?: string;
    beneficiary_bank_code?: string | null;
  };
  return [
    h("h3", {}, t("transfer")),
    money(payment.amount),
    facts([
      [t("fromAccount"), details.source_account_no],
      [t("toAccount"), details.beneficiary_account_no],
      [t("bankCode"), details.beneficiary_bank_code],
    ]),
    statusPill(payment.status),
  ];
}

/** `titled` is off where the page's own heading says the same. */
export function phone(payment: Payment, press: Press, state: PhoneState, payPage?: string, only?: string[], titled = true): HTMLElement {
  const screen = {
    qris: () => qris(payment),
    va: () => virtualAccount(payment, state),
    debit: () => approval(payment, titled),
    transfer: () => transfer(payment),
  }[payment.product]();
  return h(
    "div",
    { className: "phone", attrs: { "data-region": "phone" } },
    screen,
    actions(payment, press, state, only),
    payment.expires_at && payment.status === "03"
      ? h("p", { className: "hint" }, `${t("expires")} ${moment(payment.expires_at, currentLanguage())}`)
      : null,
    payPage ? h("a", { href: payPage, attrs: { "data-app": "", "data-k": "pay-page" } }, t("openPayPage")) : null,
  );
}
