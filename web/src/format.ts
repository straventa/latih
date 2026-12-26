import type { Language } from "./i18n.ts";

/** `Rp 1.250.000`, with `,50` only when there are cents. Never wraps. */
export function rupiah(hundredths: number): string {
  const whole = Math.floor(hundredths / 100).toString().replace(/\B(?=(\d{3})+$)/g, ".");
  const cents = hundredths % 100;
  return `Rp\u00a0${whole}${cents ? "," + String(cents).padStart(2, "0") : ""}`;
}

/** The hundredths of a SNAP amount such as `25000.00`. */
export function hundredths(value: string): number {
  return Math.round(Number(value) * 100);
}

/**
 * `25000` or `25.000` as typed, to `25000.00`; `null` if it is not rupiah. A dot
 * only parts thousands: `25000.00` is refused, not read as 2.500.000.
 */
export function snapAmount(typed: string): string | null {
  const text = typed.replace(/\s/g, "");
  const digits = /^\d{1,3}(\.\d{3})+$/.test(text) ? text.replaceAll(".", "") : text;
  return /^[1-9]\d{0,9}$/.test(digits) ? `${digits}.00` : null;
}

const MONTHS: Record<Language, string> = {
  en: "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec",
  id: "Jan Feb Mar Apr Mei Jun Jul Agu Sep Okt Nov Des",
};

/** `25 Dec 2026 · 10:00:05 WIB` for a time the simulator wrote, in Jakarta. */
export function moment(iso: string, language: Language): string {
  const found = /^(\d{4})-(\d\d)-(\d\d)T(\d\d:\d\d:\d\d)/.exec(iso);
  if (!found) return iso;
  const [, year, month, day, time] = found;
  return `${Number(day)} ${MONTHS[language].split(" ")[Number(month) - 1]} ${year} · ${time} WIB`;
}
