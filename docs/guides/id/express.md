# Menambahkan Latih ke aplikasi Express

[English](../express.md) · [Laravel](laravel.md) · [GitHub Actions](github-actions.md) · [Memperbaiki pemeriksaan yang gagal](fix-failed-checks.md)

Di akhir panduan ini, aplikasi Anda bisa membuat order QRIS, menerima callback pembayaran, dan mencatat pembayarannya tepat satu kali; `latih check` pun lulus. Waktunya sekitar 20 menit. Langkah yang sama berlaku untuk virtual account, e-wallet, dan transfer; hanya path dan field-nya yang berbeda.

Anda perlu Node 24 dan `latih` yang [sudah dipasang](../../../README.id.md#memasang).

**TEST - NOT A PAYMENT (ini uji coba, bukan pembayaran).** Latih mengikuti dokumen SNAP yang terbuka untuk umum. Penyedia Anda bisa saja berbeda, jadi cocokkan dengan dokumennya sebelum go-live.

## 1. Pasang library

`latih-snap` memverifikasi callback dan menandatangani request. Library ini belum ada di npm, jadi ambil kodenya dengan `git clone --branch v0.1.0 https://github.com/straventa/latih`, bangun library-nya dari hasil clone itu, dan simpan file-nya di aplikasi:

```sh
export LATIH=/path/to/your/clone
(cd $LATIH/node && npm ci && npm pack)
```

Di folder aplikasi Anda:

```sh
mkdir -p vendor
cp $LATIH/node/latih-snap-0.1.0.tgz vendor/
npm install express ./vendor/latih-snap-0.1.0.tgz
```

Kode di bawah memakai `import`, jadi `package.json` perlu berisi `"type": "module"`.

## 2. Buat kunci uji coba

Simpan ini sebagai `latih-setup.sh`. Skrip ini membuat kunci uji coba dan menulis pengaturan aplikasi Anda ke `.env.latih`:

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

Jalankan sekali, dan jangan masukkan hasilnya ke git:

```sh
sh latih-setup.sh
printf '%s\n' .latih/ .env.latih latih.toml shop.db node_modules/ >>.gitignore
```

Di produksi, nama yang sama berisi nilai dari penyedia Anda, tanpa `LATIH_TEST_ROUTES`.

## 3. Panggil penyedia

`snap.js` membuat QR dan menanyakan apakah QR itu sudah dibayar:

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

## 4. Terima callback

`payments.js` menyimpan order di SQLite, yang sudah ada di dalam Node. Silakan pakai database Anda sendiri, tetapi pertahankan **unique key** pada nomor referensi dari penyedia. Kunci itulah yang membuat callback berulang tidak berbahaya.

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

`52` adalah kode layanan untuk callback QRIS. Kode lainnya ada di [README library](../../../node/README.md#a-callback-handler).

## 5. Tambahkan route uji coba

`latih check` perlu membuat order dan menghitung berapa kali pembayarannya dicatat. Route ini tidak memakai login, jadi **jangan pernah** ada di produksi:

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

## 6. Gabungkan

Di `app.js`, pasang `payments` **sebelum** `express.json()`. Sesudahnya, body mentah sudah tidak ada.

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

## 7. Periksa

```sh
node --env-file=.env.latih app.js
```

Di terminal kedua, di folder yang sama:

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

Ada yang gagal? Lihat [Memperbaiki pemeriksaan yang gagal](fix-failed-checks.md).

## 8. Bayar sendiri sebuah order

Biarkan aplikasi tetap berjalan, lalu jalankan Latih sebagai penyedia di terminal kedua:

```sh
latih up
```

Di terminal ketiga, buat sebuah order:

```console
$ curl -s http://127.0.0.1:3000/latih/create -H 'Content-Type: application/json' -d '{"product":"qris"}'
{"partnerReferenceNo":"3f0c1f52-8f0e-4b8e-9d5b-6a1c2e7d4b90","referenceNo":"sPjIL0J7iB2flzOOYdO2","amount":"10000.00"}
```

Buka http://127.0.0.1:8520 dan bayar di sana, atau pakai `referenceNo` yang Anda terima:

```sh
curl -s http://127.0.0.1:8520/_latih/command -H 'Content-Type: application/json' \
  -d '{"type":"qris","action":"pay","reference_no":"sPjIL0J7iB2flzOOYdO2"}'
```

Latih mengirim callback, dan aplikasi Anda sudah mencatat pembayarannya. Tanyakan dengan `partnerReferenceNo` yang Anda terima:

```console
$ curl -s http://127.0.0.1:3000/latih/probe -H 'Content-Type: application/json' -d '{"partnerReferenceNo":"3f0c1f52-8f0e-4b8e-9d5b-6a1c2e7d4b90"}'
{"credits":1}
```

## Sebelum go-live

- `LATIH_TEST_ROUTES` tidak diisi di produksi, dan `/latih/create` di sana menjawab 404.
- Kunci, client ID, dan alamat berasal dari penyedia Anda.
- Ada proses terjadwal yang menjalankan `reconcile` untuk order yang belum dibayar, misalnya setiap beberapa menit.
- Sandbox milik penyedia Anda juga sudah diuji. Lulus di sini bukan sertifikasi.

Berikutnya: [jalankan pemeriksaan ini di setiap push](github-actions.md).
