# Memperbaiki pemeriksaan yang gagal

[English](../fix-failed-checks.md) · [Express](express.md) · [Laravel](laravel.md) · [GitHub Actions](github-actions.md)

Cari nama yang ditampilkan `latih check`. Setiap bagian menjelaskan apa yang diperiksa, mengapa itu penting, dan apa yang perlu diubah. Pada kode, baris merah (`-`) adalah bug dan baris hijau (`+`) adalah perbaikannya. Kodenya dari [panduan Express](express.md); kesalahan yang sama terjadi di bahasa apa pun.

Perbaiki `paid` lebih dulu. Selama itu gagal, yang lain tidak diperiksa.

## `paid`

Callback yang benar untuk order yang belum dibayar. Aplikasi Anda harus menjawab `2005200` dan mencatat pembayaran satu kali.

Laporannya menyebut URL yang dipanggil. Kalau aplikasi Anda menolak callback itu, selain dengan 404 atau 5xx, request-nya disimpan di `.latih/paid_request.txt` dan laporan menampilkan perintah `latih explain` untuk file itu. Jalankan persis seperti yang ditampilkan. Kalau hasilnya signature benar, bedanya ada di aplikasi Anda: bandingkan string yang ditampilkan dengan yang dibuat aplikasi Anda. File itu dihapus setiap kali pemeriksaan dimulai. Isinya bisa memuat access token uji coba, jadi jangan dibagikan.

**Jawabannya 401 atau 500.** Paling sering karena body sudah di-parse sebelum signature diperiksa. Signature mencakup byte persis seperti yang dikirim, bukan hasil susun ulang di aplikasi Anda:

```diff
+app.use(payments);
 app.use(express.json());
-app.use(payments);
```

**Jawabannya 400.** Kemungkinan body di-parse sebelum diverifikasi, seperti di atas, atau aplikasi Anda menolak header atau field yang diharapkannya.

**Jawabannya 404.** Dengan response code milik callback ini, misalnya `4045201` untuk QRIS, path-nya sudah benar: aplikasi Anda tidak menemukan atau tidak menerima order itu, jadi bandingkan reference dan amount. Tanpa kode itu, tidak ada yang menjawab di path yang dipanggil. Kalau aplikasi Anda menerima callback di path lain, sebutkan di `[callback_urls]` pada `latih.toml`.

**Dengan `hmac` jawabannya 401 dengan case `01`**, misalnya `4015201`. Aplikasi Anda tidak mengenali access token-nya: cari token itu di tempat route token Anda menyimpannya.

**Jawabannya masih 401.** Jalankan [`latih explain`](../../../README.id.md#mengapa-signature-saya-salah) pada request itu. Periksa juga:

- kuncinya: untuk `rsa` harus kunci publik penyedia, `.latih/provider_public.pem`, bukan milik Anda sendiri; untuk `hmac`, client secret
- `signing` di `latih.toml`: aplikasi Anda harus memakai yang sama, `rsa` atau `hmac`
- proxy atau prefix route yang mengubah path: pakai path seperti saat dikirim

**Jawabannya 500 atau 5xx lain.** Lihat log aplikasi Anda.

**Jawabannya 200 dengan 0 credits.** Catat pembayaran sebelum menjawab. Kalau itu dikerjakan oleh queue, jalankan queue-nya langsung saat pengujian.

## `raw-body`

Callback yang benar, dengan JSON berisi byte yang berubah kalau ditulis ulang: `\/` di samping `/`, dan `\u00e9` di samping `é`. Aplikasi Anda harus menjawab `2005200` dan mencatat pembayaran satu kali.

**Bug-nya:** aplikasi Anda mem-parse JSON, menulisnya lagi, lalu memverifikasi salinan itu. Signature mencakup byte persis seperti yang dikirim. JavaScript, PHP, dan bahasa lain tidak selalu menulis setiap karakter seperti saat diterima, sehingga callback asli dengan byte seperti itu ditolak dan order tetap belum dibayar. Belum ada penyedia yang terlihat mengirimnya; aturannya tetap: verifikasi apa yang Anda terima.

**Perbaikannya:** simpan body mentah, verifikasi byte itu, lalu parse byte yang sama.

<!-- doc: breaks raw-body -->
```diff
-    body: Buffer.from(JSON.stringify(JSON.parse(req.body))),
+    body: req.body,
```

**Express.** `express.raw` pada route callback, dipasang sebelum `express.json()`, memberikan byte itu sebagai `req.body`. Kalau `express.json()` juga harus memproses route itu, minta ia menyimpan salinannya:

<!-- doc: skip the same fix where express.json() is used for every route -->
```diff
-app.use(express.json());
+app.use(express.json({ verify: (req, res, raw) => (req.rawBody = raw) }));
@@
-    body: Buffer.from(JSON.stringify(req.body)),
+    body: req.rawBody,
```

**Laravel.** Pakai `$request->getContent()`. Jangan pernah menyusun ulang body dari `$request->all()` atau `$request->json()`:

<!-- doc: skip the app of this part is in JavaScript; the Laravel guide already reads the raw bytes -->
```diff
-    json_encode($request->all()),
+    $request->getContent(),
```

## `bad-signature`

Callback ditandatangani dengan kunci lain. Tanpa pemeriksaan ini, siapa pun yang tahu alamat Anda bisa menandai order sebagai sudah dibayar. Hentikan pemrosesan kalau signature-nya salah; mencatatnya di log saja tidak cukup:

```diff
-  if (!result.ok) console.warn(result.reason);
-  const paid = JSON.parse(req.body);
+  if (!result.ok) return reject(result.reason, "52");
+  const paid = JSON.parse(result.callback.body);
```

## `missing-signature`

Callback datang tanpa `X-SIGNATURE`, lalu dengan `X-SIGNATURE` yang kosong. Jawab dengan 4xx. Crash, yang menjawab 500, juga dianggap gagal, dan sering terjadi karena header dibaca sebelum diperiksa:

```diff
 function handle(req) {
-  console.log("callback", req.headers["x-signature"].slice(0, 8));
   const result = verifier.verify({
```

## `tampered-body`

Signature-nya asli, tetapi body-nya diubah di jalan. Kalau hanya ini yang gagal, berarti yang diverifikasi aplikasi Anda berbeda dari yang dibacanya. Verifikasi body mentah, lalu baca byte yang sama itu, seperti pada [`bad-signature`](#bad-signature).

## `wrong-path`

Signature dibuat untuk path lain. Kalau hanya ini yang gagal, path tidak ikut diverifikasi, atau diambil dari tempat lain, bukan dari request. Pakai path seperti saat dikirim, lengkap dengan query-nya, misalnya `req.originalUrl`. Perbaikan untuk [`bad-signature`](#bad-signature) sudah mencakup ini.

## `wrong-amount`

Signature-nya benar, tetapi jumlahnya bukan jumlah pada order. Bandingkan jumlah dan mata uang dengan order Anda sendiri:

```diff
-  credit(order);
-  return ack("52");
+  if (paid.amount?.value !== order.amount || paid.amount?.currency !== "IDR") {
+    return reject("invalid-amount", "52");
+  }
+  credit(order);
+  return ack("52");
```

## `not-paid`

Callback-nya asli, tetapi isinya mengatakan pembayaran gagal. Callback tidak berarti uang sudah masuk: catat pembayaran hanya untuk status `00`. Tetap jawab dengan sukses, karena kalau tidak, penyedia akan mengirimnya lagi.

```diff
-  if (!paid.latestTransactionStatus) return ack("52");
+  if (paid.latestTransactionStatus !== "00") return ack("52");
```

## `duplicate-same-id`

Callback yang sama datang dua kali, dan itu wajar: penyedia mengulanginya kalau jawaban Anda lambat atau hilang. Atur database agar hanya mengizinkan satu catatan untuk setiap referensi, dan jawab pengulangannya dengan sukses:

```diff
   CREATE TABLE IF NOT EXISTS credits (
-    reference TEXT NOT NULL,
+    reference TEXT PRIMARY KEY,
     order_id TEXT NOT NULL
```

## `duplicate-new-id`

Pembayaran yang sama datang dua kali, masing-masing dengan `X-EXTERNAL-ID` yang berbeda. Header itu menandai pesannya, bukan pembayarannya, dan tidak dicakup oleh signature. Pakai `originalReferenceNo` dari body yang ditandatangani sebagai kunci:

```diff
-function credit(order, key = order.reference) {
+function credit(order) {
   // The key refuses a second credit, also when two callbacks arrive together.
-  db.prepare("INSERT OR IGNORE INTO credits VALUES (?, ?)").run(key, order.id);
+  db.prepare("INSERT OR IGNORE INTO credits VALUES (?, ?)").run(order.reference, order.id);
 }
@@
-  credit(order, req.headers["x-external-id"]);
+  credit(order);
   return ack("52");
```

## `concurrent`

Callback yang sama datang lima kali bersamaan. Pola "lihat dulu sudah dibayar atau belum, lalu catat" gagal di sini: kelimanya melihat sebelum ada satu pun yang menulis. Kerjakan keduanya dalam satu langkah di database, dengan unique key seperti pada [`duplicate-same-id`](#duplicate-same-id), atau lakukan lock pada order itu di dalam transaksi.

## `reordered`

Setelah "sudah dibayar", datang status lama "menunggu". Urutan callback bisa acak. Setelah order dibayar, status yang lebih lama tidak mengubah apa pun:

```diff
-  if (paid.latestTransactionStatus !== "00") {
-    db.prepare("DELETE FROM credits WHERE order_id = ?").run(order.id);
-    return ack("52");
-  }
+  if (paid.latestTransactionStatus !== "00") return ack("52");
```

## `forged-token`

Hanya untuk callback HMAC. Signature-nya benar, tetapi aplikasi Anda tidak pernah mengeluarkan access token itu. Periksa signature lebih dulu, lalu cari token itu di antara yang pernah Anda keluarkan:

```diff
   if (!result.ok) return reject(result.reason, "52");
+  if (!issuedTokens.has(result.callback.accessToken)) return reject("invalid-token", "52");
```

[Aplikasi contoh dari library](../../../node/example/server.mjs) memuat semuanya, dengan token yang punya masa berlaku.

## `late`

Aplikasi Anda bertanya ke penyedia, tahu bahwa order sudah dibayar, dan mencatatnya. Lalu callback-nya datang juga. Kedua jalur harus memakai fungsi dan kunci yang sama, supaya yang kedua tidak mengubah apa pun. Penyebab yang paling sering adalah yang dijelaskan di [`duplicate-new-id`](#duplicate-new-id).

## `dropped`

Callback-nya tidak pernah datang. Route `reconcile_path` Anda harus bertanya ke penyedia dan mencatat pembayarannya. Bandingkan status dengan `00`; isinya kode, bukan kata:

```diff
-  return reply.latestTransactionStatus === "paid";
+  return reply.latestTransactionStatus === "00";
```

Di produksi, jalankan pertanyaan yang sama secara berkala untuk order yang belum dibayar.

## "not checked"

Pemeriksaan tidak bisa dijalankan, dan exit code-nya 2. Alasannya ada di baris itu:

| Tulisannya | Yang perlu dilakukan |
|---|---|
| `` `paid` failed `` | perbaiki [`paid`](#paid) lebih dulu |
| `no reconciliation route in latih.toml` | hapus tanda `#` di depan `reconcile_path`, dan tambahkan route itu |
| `the create route failed` atau `answered HTTP ...` | jalankan aplikasi Anda, dan periksa `app_url` dan `create_path` di `latih.toml` |
| `the create route did not make this order through Latih` | arahkan aplikasi Anda ke `http://127.0.0.1:8520` sebagai penyedia |

## "warning"

Aplikasi menolak callback itu, tetapi dengan kode yang berbeda dari yang ditentukan SNAP. Barisnya menampilkan keduanya. Pemeriksaan tidak dianggap gagal, tetapi penyedia bisa mengartikan jawaban Anda secara berbeda.
