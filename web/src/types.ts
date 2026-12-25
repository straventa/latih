/** The JSON the simulator gives and takes: see crates/latih-sandbox. */

export type Product = "qris" | "va" | "debit" | "transfer";

export type Signing = "rsa" | "hmac";

export type Command = { type: string; [field: string]: unknown };

export type Payment = {
  product: Product;
  reference_no: string;
  partner_reference_no: string;
  status: string;
  status_text: string;
  /** Rupiah in hundredths. */
  amount: number | null;
  refunded: number;
  created_at: string;
  paid_at: string | null;
  expires_at: string | null;
  actions: Command[];
  details: { [name: string]: unknown };
};

export type RequestEntry = {
  at: string;
  method: string;
  path: string;
  headers: [string, string][];
  body: string;
  status: number;
  reply: string;
  mistake: string | null;
};

export type CallbackEntry = {
  id: number;
  product: Product | null;
  reference_no: string;
  url: string;
  headers: [string, string][];
  body: string;
  fault: string | null;
  attempt: number;
  at: string;
  outcome: "waiting" | "succeeded" | "failed" | "dropped" | "not_sent";
  status: number | null;
  answer: string;
  next_retry_at: string | null;
  curl: string | null;
};

export type View = {
  now: string;
  offset_seconds: number;
  next_reply: { kind: string } | null;
  payments: Payment[];
  requests: RequestEntry[];
  callbacks: CallbackEntry[];
  waiting_callbacks: number;
  callback_signing: Signing;
};

export type Outcome = { reference_no: string | null; data: unknown };

/** An order of the demo shop on the public site. */
export type Order = {
  product: Product;
  partner_reference_no: string;
  reference_no: string | null;
  amount: string;
  credits: number;
};
