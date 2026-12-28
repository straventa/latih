# Add Latih to an Express app

[Bahasa Indonesia](id/express.md) · [Laravel](laravel.md) · [GitHub Actions](github-actions.md) · [Fix a failed check](fix-failed-checks.md)

At the end your app makes a QRIS order, receives the payment callback, credits the order once, and `latih check` passes. It takes about 20 minutes. The same steps work for virtual accounts, e-wallet and transfers; only the paths and fields differ.

You need Node 24, and `latih` [installed](../../README.md#install).

**TEST - NOT A PAYMENT.** Latih follows public SNAP documents. Your provider may differ, so compare with its documents before you go live.

## 1. Install the library

`latih-snap` verifies callbacks and signs requests. It is not on npm yet, so get the code with `git clone --branch v0.1.0 https://github.com/straventa/latih`, build the library from that clone and keep the file in your app:

```sh
export LATIH=/path/to/your/clone
(cd $LATIH/node && npm ci && npm pack)
```

In the folder of your app:

<!-- doc: also npm init -y && npm pkg set type=module -->
```sh
mkdir -p vendor
cp $LATIH/node/latih-snap-0.1.0.tgz vendor/
npm install express ./vendor/latih-snap-0.1.0.tgz
```

The code below uses `import`, so `package.json` needs `"type": "module"`.

## 2. Make the test keys

Save this as `latih-setup.sh`. It makes test keys and writes the settings of your app to `.env.latih`:

<!-- doc: file latih-setup.sh -->
```sh
set -eu
latih init
# Also run the scenario `dropped`, which needs the third test route.
sed -i.bak 's/^# reconcile_path/reconcile_path/' latih.toml
rm latih.toml.bak
cat >.env.latih <<END
SNAP_URL=http://127.0.0.1:8520
SNAP_CLIENT_ID=$(cat .latih/client_id)
SNAP_CLIENT_SECRET=$(cat .latih/client_secret)
SNAP_PRIVATE_KEY_FILE=.latih/app_private.pem
SNAP_PROVIDER_KEY_FILE=.latih/provider_public.pem
LATIH_TEST_ROUTES=1
END
```

Run it once, and keep the results out of git:

```sh
sh latih-setup.sh
printf '%s\n' .latih/ .env.latih latih.toml shop.db node_modules/ >>.gitignore
```

In production the same names hold the values from your provider, without `LATIH_TEST_ROUTES`.

## 3. Call the provider

`snap.js` makes a QR and asks whether one was paid:

<!-- doc: file snap.js -->
```js
import { readFileSync } from "node:fs";
import { signTokenRequest, signTransaction, TokenCache } from "latih-snap";

const { SNAP_URL, SNAP_CLIENT_ID: clientId, SNAP_CLIENT_SECRET: clientSecret } = process.env;
const privateKey = readFileSync(process.env.SNAP_PRIVATE_KEY_FILE, "utf8");

async function post(path, body, headers) {
  const response = await fetch(SNAP_URL + path, {
    method: "POST",
    headers,
    body,
    signal: AbortSignal.timeout(5000),
  });
  return response.json();
}

const tokens = new TokenCache(() =>
  post(
    "/v1.0/access-token/b2b",
    '{"grantType":"client_credentials"}',
    signTokenRequest({ clientId, privateKey }),
  ),
);

async function call(path, value, retry = true) {
  const accessToken = await tokens.get();
  const body = JSON.stringify(value);
  const reply = await post(path, body, {
    ...signTransaction({ method: "POST", path, body, clientSecret, accessToken }),
    "X-PARTNER-ID": clientId,
    "X-EXTERNAL-ID": `${Date.now()}${Math.floor(Math.random() * 1e6)}`,
    "CHANNEL-ID": "95221",
  });
  // 401xx01: the provider no longer knows this token. Get a new one, once.
  if (retry && /^401..01$/.test(reply.responseCode)) {
    tokens.forget(accessToken);
    return call(path, value, false);
  }
  if (!/^2/.test(reply.responseCode)) throw new Error(`the provider answered ${reply.responseCode}`);
  return reply;
}

export function createQr(orderId, amount) {
  return call("/v1.0/qr/qr-mpm-generate", {
    partnerReferenceNo: orderId,
    amount: { value: amount, currency: "IDR" },
    merchantId: "EXAMPLE",
  });
}

export async function isPaid(reference) {
  const reply = await call("/v1.0/qr/qr-mpm-query", {
    originalReferenceNo: reference,
    serviceCode: "47",
  });
  return reply.latestTransactionStatus === "00";
}
```

## 4. Receive the callback

`payments.js` keeps orders in SQLite, which Node includes. Use your own database instead, but keep the **unique key** on the provider's reference: it is what makes a repeated callback harmless.

<!-- doc: file payments.js -->
```js
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import express from "express";
import { ack, reject, Verifier } from "latih-snap";
import { createQr, isPaid } from "./snap.js";

const db = new DatabaseSync("shop.db");
db.exec(`
  CREATE TABLE IF NOT EXISTS orders (
    id TEXT PRIMARY KEY,
    reference TEXT NOT NULL UNIQUE,
    amount TEXT NOT NULL
  );
  CREATE TABLE IF NOT EXISTS credits (
    reference TEXT PRIMARY KEY,
    order_id TEXT NOT NULL
  );
`);

export async function createOrder(id, amount) {
  const qr = await createQr(id, amount);
  db.prepare("INSERT INTO orders VALUES (?, ?, ?)").run(id, qr.referenceNo, amount);
  return { id, reference: qr.referenceNo, qrContent: qr.qrContent };
}

export const findOrder = (id) => db.prepare("SELECT * FROM orders WHERE id = ?").get(id);

export const countCredits = (id) =>
  db.prepare("SELECT count(*) AS n FROM credits WHERE order_id = ?").get(id).n;

function credit(order) {
  // The key refuses a second credit, also when two callbacks arrive together.
  db.prepare("INSERT OR IGNORE INTO credits VALUES (?, ?)").run(order.reference, order.id);
}

/** For a callback that never came. Run it regularly for unpaid orders. */
export async function reconcile(order) {
  if (await isPaid(order.reference)) credit(order);
}

const verifier = new Verifier({
  mode: "rsa",
  key: readFileSync(process.env.SNAP_PROVIDER_KEY_FILE, "utf8"),
});

function handle(req) {
  const result = verifier.verify({
    method: req.method,
    path: req.originalUrl,
    headers: req.headers,
    body: req.body,
  });
  if (!result.ok) return reject(result.reason, "52");
  const paid = JSON.parse(result.callback.body);

  const order = findOrder(paid.originalPartnerReferenceNo);
  if (!order || order.reference !== paid.originalReferenceNo) return reject("not-found", "52");
  if (paid.latestTransactionStatus !== "00") return ack("52");
  if (paid.amount?.value !== order.amount || paid.amount?.currency !== "IDR") {
    return reject("invalid-amount", "52");
  }
  credit(order);
  return ack("52");
}

export const payments = express.Router();

// The signature covers the bytes as sent, so take the raw body here.
payments.post("/v1.0/qr/qr-mpm-notify", express.raw({ type: "*/*", limit: "64kb" }), (req, res) => {
  const { status, headers, body } = handle(req);
  res.status(status).set(headers).send(body);
});
```

`52` is the service code of a QRIS callback. The other codes are in the [README of the library](../../node/README.md#a-callback-handler).

## 5. Add the test routes

`latih check` must make an order and count its credits. These routes need no login, so they must **never** be in production:

<!-- doc: file latih-routes.js -->
```js
import { randomUUID } from "node:crypto";
import express from "express";
import { countCredits, createOrder, findOrder, reconcile } from "./payments.js";

export const latihRoutes = express.Router();
latihRoutes.use(express.json());

latihRoutes.post("/create", async (req, res) => {
  if (req.body.product !== "qris") return res.status(400).json({ error: "only qris" });
  const amount = "10000.00";
  const order = await createOrder(randomUUID(), amount);
  res.json({ partnerReferenceNo: order.id, referenceNo: order.reference, amount });
});

latihRoutes.post("/probe", (req, res) => {
  res.json({ credits: countCredits(req.body.partnerReferenceNo) });
});

latihRoutes.post("/reconcile", async (req, res) => {
  await reconcile(findOrder(req.body.partnerReferenceNo));
  res.json({});
});
```

## 6. Put it together

In your `app.js`, mount `payments` **before** `express.json()`. After it, the raw body is gone.

<!-- doc: file app.js -->
```js
import express from "express";
import { payments } from "./payments.js";

const app = express();
app.use(payments);
app.use(express.json());

if (process.env.LATIH_TEST_ROUTES === "1") {
  const { latihRoutes } = await import("./latih-routes.js");
  app.use("/latih", latihRoutes);
}

app.listen(3000, "127.0.0.1", () => console.log("http://127.0.0.1:3000"));
```

## 7. Check it

<!-- doc: background http://127.0.0.1:3000 -->
```sh
node --env-file=.env.latih app.js
```

In a second terminal, in the same folder:

```console
$ latih check
  pass         paid               2005200, 1 credit
  pass         bad-signature      4015200, 0 credits
  pass         missing-signature  4005202, 0 credits
  pass         tampered-body      4015200, 0 credits
  pass         wrong-path         4015200, 0 credits
  pass         wrong-amount       4045213, 0 credits
  pass         not-paid           2005200, 0 credits
  pass         duplicate-same-id  2005200, 1 credit
  pass         duplicate-new-id   2005200, 1 credit
  pass         concurrent         2005200, 1 credit
  pass         reordered          2005200, 1 credit
  skipped      forged-token       only for HMAC callbacks
  pass         late               2005200, 1 credit
  pass         dropped            1 credit

0 failed, 0 not checked. Unofficial test, not an ASPI or bank result.
TEST - NOT A PAYMENT
```

Something failed? See [Fix a failed check](fix-failed-checks.md).

## 8. Pay an order yourself

Keep your app running and start Latih as the provider in the second terminal:

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

In a third terminal, make an order:

```console
$ curl -s http://127.0.0.1:3000/latih/create -H 'Content-Type: application/json' -d '{"product":"qris"}'
{"partnerReferenceNo":"3f0c1f52-8f0e-4b8e-9d5b-6a1c2e7d4b90","referenceNo":"sPjIL0J7iB2flzOOYdO2","amount":"10000.00"}
```

Open http://127.0.0.1:8520 and pay it there, or use the `referenceNo` you got:

```sh
curl -s http://127.0.0.1:8520/_latih/command -H 'Content-Type: application/json' \
  -d '{"type":"qris","action":"pay","reference_no":"sPjIL0J7iB2flzOOYdO2"}'
```

Latih sends the callback, and your app has credited the order. Ask with the `partnerReferenceNo` you got:

<!-- doc: also sleep 1 -->
```console
$ curl -s http://127.0.0.1:3000/latih/probe -H 'Content-Type: application/json' -d '{"partnerReferenceNo":"3f0c1f52-8f0e-4b8e-9d5b-6a1c2e7d4b90"}'
{"credits":1}
```

<!-- doc: stop -->
## Before you go live

- `LATIH_TEST_ROUTES` is not set in production, and `/latih/create` answers 404 there.
- The keys, the client ID and the address come from your provider.
- Something runs `reconcile` for unpaid orders, for example every few minutes.
- Your provider's own sandbox has been tested too. Passing here is not a certification.

Next: [run the check on every push](github-actions.md).
