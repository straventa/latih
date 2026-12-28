# Fix a failed check

[Bahasa Indonesia](id/fix-failed-checks.md) · [Express](express.md) · [Laravel](laravel.md) · [GitHub Actions](github-actions.md)

Find the name that `latih check` printed. Each part says what the check does, why it matters and what to change. In the code, a red line (`-`) is the bug and a green line (`+`) is the fix. The code is from [the Express guide](express.md); the same mistakes happen in any language.

Fix `paid` first. While it fails, nothing else is checked.

## `paid`

A correct callback for an unpaid order. Your app must answer `2005200` and credit the order once.

The report names the URL that was called. When your app refuses the callback, other than with 404 or 5xx, the request is kept in `.latih/paid_request.txt` and the report prints the `latih explain` command for it. Run it as printed. If it says the signature is correct, the difference is in your app: compare the string it shows with the one your app makes. The file is removed at the start of each run. It can hold a test access token, so do not share it.

**It answers 401 or 500.** Most often the body was parsed before the signature was checked. The signature covers the bytes as sent, not your copy of them:

<!-- doc: breaks paid -->
```diff
+app.use(payments);
 app.use(express.json());
-app.use(payments);
```

**It answers 400.** The body was probably parsed before it was verified, as above, or your app refuses a header or field it expects.

**It answers 404.** With a response code of this callback, such as `4045201` for QRIS, the path is right: your app did not find or accept the order, so compare the reference and amount. Without one, nothing answers at the path that was called. If your app serves the callback on another path, name it under `[callback_urls]` in `latih.toml`.

**With `hmac` it answers 401 with case `01`**, such as `4015201`. Your app did not recognise the access token: look it up where your token route keeps it.

**It still answers 401.** Run [`latih explain`](../../README.md#why-is-my-signature-wrong) on the request. Look also at:

- the key: with `rsa` it must be the provider's public key, `.latih/provider_public.pem`, not your own; with `hmac`, the client secret
- `signing` in `latih.toml`: your app must use the same, `rsa` or `hmac`
- a proxy or a route prefix that changes the path: use the path as it was sent

**It answers 500 or another 5xx.** Look in your app's own log.

**It answers 200 with 0 credits.** Credit the order before you answer. If a queue does it later, let the queue run at once in tests.

## `raw-body`

A correct callback whose JSON holds bytes that change when it is written again: `\/` next to `/`, and `\u00e9` next to `é`. Your app must answer `2005200` and credit the order once.

**The bug:** your app parses the JSON, writes it again, and verifies that copy. The signature covers the bytes as sent. JavaScript, PHP and other languages do not write every character the way it came, so a real callback with such bytes is refused and the order stays unpaid. No provider was seen sending them; the rule is still to verify what you received.

**The fix:** keep the raw body, verify those bytes, and parse the same bytes afterwards.

<!-- doc: breaks raw-body -->
```diff
-    body: Buffer.from(JSON.stringify(JSON.parse(req.body))),
+    body: req.body,
```

**Express.** `express.raw` on the callback route, mounted before `express.json()`, gives the bytes as `req.body`. If `express.json()` must see the route too, let it keep a copy:

<!-- doc: skip the same fix where express.json() is used for every route -->
```diff
-app.use(express.json());
+app.use(express.json({ verify: (req, res, raw) => (req.rawBody = raw) }));
@@
-    body: Buffer.from(JSON.stringify(req.body)),
+    body: req.rawBody,
```

**Laravel.** Take `$request->getContent()`. Never build the body again from `$request->all()` or `$request->json()`:

<!-- doc: skip the app of this part is in JavaScript; the Laravel guide already reads the raw bytes -->
```diff
-    json_encode($request->all()),
+    $request->getContent(),
```

## `bad-signature`

The callback was signed with another key. Without this check, anyone who knows your address can mark an order as paid. Stop when the signature is wrong; writing it to the log is not enough:

<!-- doc: breaks bad-signature, missing-signature, tampered-body, wrong-path -->
```diff
-  if (!result.ok) console.warn(result.reason);
-  const paid = JSON.parse(req.body);
+  if (!result.ok) return reject(result.reason, "52");
+  const paid = JSON.parse(result.callback.body);
```

## `missing-signature`

The callback has no `X-SIGNATURE`, then an empty one. Answer 4xx. A crash, which answers 500, fails too, and it often comes from reading the header before checking it:

<!-- doc: breaks missing-signature -->
```diff
 function handle(req) {
-  console.log("callback", req.headers["x-signature"].slice(0, 8));
   const result = verifier.verify({
```

## `tampered-body`

The signature is real, but the body was changed on the way. If only this check fails, your app verifies something else than it reads. Verify the raw body, then read those same bytes, as in [`bad-signature`](#bad-signature).

## `wrong-path`

The signature was made for another path. If only this check fails, the path is missing from what you verify, or it is taken from somewhere other than the request. Use the path as it was sent, with its query, such as `req.originalUrl`. The fix for [`bad-signature`](#bad-signature) covers it.

## `wrong-amount`

The signature is right, but the amount is not the amount of the order. Compare amount and currency with your own order:

<!-- doc: breaks wrong-amount -->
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

The callback is real, but says that the payment failed. A callback does not mean money: credit only for status `00`. Still answer with success, or the provider sends it again.

<!-- doc: breaks not-paid -->
```diff
-  if (!paid.latestTransactionStatus) return ack("52");
+  if (paid.latestTransactionStatus !== "00") return ack("52");
```

## `duplicate-same-id`

The same callback comes twice, which is normal: a provider repeats it when your answer was slow or lost. Let the database allow only one credit for each reference, and answer the repeat with success:

<!-- doc: breaks duplicate-same-id, duplicate-new-id, concurrent, late -->
```diff
   CREATE TABLE IF NOT EXISTS credits (
-    reference TEXT NOT NULL,
+    reference TEXT PRIMARY KEY,
     order_id TEXT NOT NULL
```

## `duplicate-new-id`

The same payment comes twice, each time with another `X-EXTERNAL-ID`. That header names the message, not the payment, and no signature covers it. Use `originalReferenceNo` from the signed body as the key:

<!-- doc: breaks duplicate-new-id, late -->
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

The same callback comes five times at once. "Look whether it was paid, then credit" fails here: all five look before one has written. Do both in one step in the database, with a unique key as in [`duplicate-same-id`](#duplicate-same-id), or lock the order in a transaction.

## `reordered`

After "paid", an older "pending" arrives. Callbacks can come in any order. Once an order is paid, an older status changes nothing:

<!-- doc: breaks reordered -->
```diff
-  if (paid.latestTransactionStatus !== "00") {
-    db.prepare("DELETE FROM credits WHERE order_id = ?").run(order.id);
-    return ack("52");
-  }
+  if (paid.latestTransactionStatus !== "00") return ack("52");
```

## `forged-token`

For HMAC callbacks only. The signature is right, but your app never gave out the access token. Check the signature first, then look the token up among those you issued:

<!-- doc: skip the app of the guide uses RSA; node/check.sh runs the full HMAC example -->
```diff
   if (!result.ok) return reject(result.reason, "52");
+  if (!issuedTokens.has(result.callback.accessToken)) return reject("invalid-token", "52");
```

The [example app of the library](../../node/example/server.mjs) has all of it, with tokens that expire.

## `late`

Your app asked the provider, learned of the payment and credited it. Then the callback comes as well. Both ways must use the same function and the same key, so that the second one changes nothing. Most often the cause is the one in [`duplicate-new-id`](#duplicate-new-id).

## `dropped`

The callback never comes. Your `reconcile_path` route must ask the provider and credit the order. Compare the status with `00`; it is a code, not a word:

<!-- doc: breaks dropped -->
```diff
-  return reply.latestTransactionStatus === "paid";
+  return reply.latestTransactionStatus === "00";
```

In production, run the same query regularly for unpaid orders.

## "not checked"

The check could not run, and the exit code is 2. The line says why:

| It says | What to do |
|---|---|
| `` `paid` failed `` | fix [`paid`](#paid) first |
| `no reconciliation route in latih.toml` | remove the `#` before `reconcile_path`, and add that route |
| `the create route failed` or `answered HTTP ...` | start your app, and look at `app_url` and `create_path` in `latih.toml` |
| `the create route did not make this order through Latih` | let your app use `http://127.0.0.1:8520` as the provider |

## "warning"

The app refused the callback, but with another code than SNAP gives for it. The line shows both. It does not fail the check, but a provider may read your answer differently.

<!-- doc: scenarios -->
