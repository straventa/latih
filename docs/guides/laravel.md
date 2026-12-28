# Add Latih to a Laravel app

[Bahasa Indonesia](id/laravel.md) · [Express](express.md) · [GitHub Actions](github-actions.md) · [Fix a failed check](fix-failed-checks.md)

At the end your app makes a QRIS order, receives the payment callback, credits the order once, and `latih check` passes. It takes about 20 minutes. The same steps work for virtual accounts, e-wallet and transfers; only the paths and fields differ.

You need Laravel 13 with a database, and `latih` [installed](../../README.md#install).

**TEST - NOT A PAYMENT.** Latih follows public SNAP documents. Your provider may differ, so compare with its documents before you go live.

## 1. Install the library

`straventa/latih-snap` verifies callbacks and signs requests. It is not on Packagist yet, so get the code with `git clone --branch v0.1.0 https://github.com/straventa/latih` and point Composer at that clone. In the folder of your app:

<!-- doc: also
composer create-project --no-interaction --no-progress --prefer-dist laravel/laravel:^13.0 shop
cd shop
-->
```sh
export LATIH=/path/to/your/clone
composer config repositories.latih path $LATIH/php
composer require straventa/latih-snap:@dev
```

## 2. Make the test keys

`latih init` makes test keys in `.latih/` and the settings in `latih.toml`. The other lines tell your app about them:

```sh
latih init
cat >>.env <<END

SNAP_URL=http://127.0.0.1:8520
SNAP_CLIENT_ID=$(cat .latih/client_id)
SNAP_CLIENT_SECRET=$(cat .latih/client_secret)
SNAP_PRIVATE_KEY_FILE=.latih/app_private.pem
SNAP_PROVIDER_KEY_FILE=.latih/provider_public.pem
LATIH_TEST_ROUTES=true
END
printf '%s\n' .latih/ latih.toml >>.gitignore
```

Then open `latih.toml` and remove the `#` before `reconcile_path`.

<!-- doc: also sed -i.bak 's/^# reconcile_path/reconcile_path/' latih.toml -->
In production the same names hold the values from your provider, without `LATIH_TEST_ROUTES`. The two key files are paths inside the folder of your app, not absolute paths. Keep them out of git and out of `public/`.

`config/snap.php`:

<!-- doc: file config/snap.php -->
```php
<?php

return [
    'url' => env('SNAP_URL'),
    'client_id' => env('SNAP_CLIENT_ID'),
    'client_secret' => env('SNAP_CLIENT_SECRET'),
    'private_key_file' => env('SNAP_PRIVATE_KEY_FILE'),
    'provider_key_file' => env('SNAP_PROVIDER_KEY_FILE'),
    'test_routes' => env('LATIH_TEST_ROUTES', false),
];
```

## 3. Make the tables

The **unique key** on the provider's reference is what makes a repeated callback harmless.

`database/migrations/2026_01_01_000000_create_qr_orders.php`:

<!-- doc: file database/migrations/2026_01_01_000000_create_qr_orders.php -->
```php
<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('qr_orders', function (Blueprint $table) {
            $table->string('id')->primary();
            $table->string('reference')->unique();
            $table->string('amount');
        });
        Schema::create('qr_credits', function (Blueprint $table) {
            $table->string('reference')->primary();
            $table->string('order_id');
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('qr_credits');
        Schema::dropIfExists('qr_orders');
    }
};
```

```sh
php artisan migrate
```

## 4. Call the provider

`app/Payments/Snap.php` makes a QR and asks whether one was paid:

<!-- doc: file app/Payments/Snap.php -->
```php
<?php

namespace App\Payments;

use Illuminate\Support\Facades\Http;
use RuntimeException;
use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\TokenCache;

class Snap
{
    private TokenCache $tokens;

    public function __construct()
    {
        $this->tokens = new TokenCache(
            fn (): array => $this->post(
                '/v1.0/access-token/b2b',
                '{"grantType":"client_credentials"}',
                Signer::signTokenRequest(
                    config('snap.client_id'),
                    file_get_contents(base_path(config('snap.private_key_file'))),
                ),
            ),
            storage_path('app/private/snap-token'),
            config('snap.client_id').' '.config('snap.url'), // whose token this is
        );
    }

    public function createQr(string $orderId, string $amount): array
    {
        return $this->call('/v1.0/qr/qr-mpm-generate', [
            'partnerReferenceNo' => $orderId,
            'amount' => ['value' => $amount, 'currency' => 'IDR'],
            'merchantId' => 'EXAMPLE',
        ]);
    }

    public function isPaid(string $reference): bool
    {
        $reply = $this->call('/v1.0/qr/qr-mpm-query', [
            'originalReferenceNo' => $reference,
            'serviceCode' => '47',
        ]);

        return $reply['latestTransactionStatus'] === '00';
    }

    private function call(string $path, array $fields, bool $retry = true): array
    {
        $token = $this->tokens->get();
        $body = json_encode($fields, JSON_THROW_ON_ERROR);
        $reply = $this->post($path, $body, [
            ...Signer::signTransaction('POST', $path, $body, config('snap.client_secret'), $token),
            'X-PARTNER-ID' => config('snap.client_id'),
            'X-EXTERNAL-ID' => (string) random_int(1, PHP_INT_MAX),
            'CHANNEL-ID' => '95221',
        ]);
        $code = $reply['responseCode'] ?? '';
        // 401xx01: the provider no longer knows this token. Get a new one, once.
        if ($retry && preg_match('/^401..01$/', $code)) {
            $this->tokens->forget($token);

            return $this->call($path, $fields, false);
        }
        if (! str_starts_with($code, '2')) {
            throw new RuntimeException("the provider answered $code");
        }

        return $reply;
    }

    private function post(string $path, string $body, array $headers): array
    {
        // The body is sent as it was signed, so do not pass an array here.
        return Http::withHeaders($headers)
            ->withBody($body, 'application/json')
            ->timeout(5)
            ->post(config('snap.url').$path)
            ->json() ?? [];
    }
}
```

## 5. Receive the callback

`app/Payments/QrOrders.php`:

<!-- doc: file app/Payments/QrOrders.php -->
```php
<?php

namespace App\Payments;

use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Response;
use Straventa\LatihSnap\Verifier;

class QrOrders
{
    public function __construct(private Snap $snap) {}

    public function create(string $amount): object
    {
        $id = (string) Str::uuid();
        $reference = $this->snap->createQr($id, $amount)['referenceNo'];
        DB::table('qr_orders')->insert(compact('id', 'reference', 'amount'));

        return $this->find($id);
    }

    public function find(string $id): ?object
    {
        return DB::table('qr_orders')->find($id);
    }

    /** For a callback that never came. Run it regularly for unpaid orders. */
    public function reconcile(object $order): void
    {
        if ($this->snap->isPaid($order->reference)) {
            $this->credit($order);
        }
    }

    public function notify(Request $request): Response
    {
        try {
            $callback = Verifier::rsa(file_get_contents(base_path(config('snap.provider_key_file'))))->verify(
                $request->method(),
                $request->getRequestUri(),
                $request->headers->all(),
                $request->getContent(), // the raw bytes, not $request->all()
            );
        } catch (Refused $e) {
            return Response::reject('52', $e->reason);
        }
        $paid = json_decode($callback->body, true);

        $order = $this->find($paid['originalPartnerReferenceNo'] ?? '');
        if ($order?->reference !== ($paid['originalReferenceNo'] ?? '')) {
            return Response::reject('52', Reason::TransactionNotFound);
        }
        if (($paid['latestTransactionStatus'] ?? '') !== '00') {
            return Response::ack('52');
        }
        if (($paid['amount']['value'] ?? null) !== $order->amount || ($paid['amount']['currency'] ?? null) !== 'IDR') {
            return Response::reject('52', Reason::InvalidAmount);
        }
        $this->credit($order);

        return Response::ack('52');
    }

    private function credit(object $order): void
    {
        // The key refuses a second credit, also when two callbacks arrive together.
        DB::table('qr_credits')->insertOrIgnore([
            'reference' => $order->reference,
            'order_id' => $order->id,
        ]);
    }
}
```

`52` is the service code of a QRIS callback. The other codes are in the [README of the library](../../php/README.md#a-handler).

## 6. Add the routes

`routes/snap.php` holds the callback:

<!-- doc: file routes/snap.php -->
```php
<?php

use App\Payments\QrOrders;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;

Route::post('/v1.0/qr/qr-mpm-notify', function (Request $request, QrOrders $orders) {
    $reply = $orders->notify($request);

    return response($reply->body, $reply->status, $reply->headers);
});
```

`routes/latih.php` holds the test routes. `latih check` uses them to make an order and count its credits. They need no login, so they must **never** be in production:

<!-- doc: file routes/latih.php -->
```php
<?php

use App\Payments\QrOrders;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

Route::post('/latih/create', function (Request $request, QrOrders $orders) {
    abort_unless($request->input('product') === 'qris', 400);
    $order = $orders->create('10000.00');

    return [
        'partnerReferenceNo' => $order->id,
        'referenceNo' => $order->reference,
        'amount' => $order->amount,
    ];
});

Route::post('/latih/probe', fn (Request $request) => [
    'credits' => DB::table('qr_credits')->where('order_id', $request->input('partnerReferenceNo'))->count(),
]);

Route::post('/latih/reconcile', function (Request $request, QrOrders $orders) {
    $orders->reconcile($orders->find($request->input('partnerReferenceNo')));

    return [];
});
```

Load both in `app/Providers/AppServiceProvider.php`. Routes loaded here get no CSRF check, which a provider could not pass:

<!-- doc: apply app/Providers/AppServiceProvider.php -->
```diff
     public function boot(): void
     {
-        //
+        $this->loadRoutesFrom(base_path('routes/snap.php'));
+        if ($this->app->environment('local', 'testing') && config('snap.test_routes')) {
+            $this->loadRoutesFrom(base_path('routes/latih.php'));
+        }
     }
```

## 7. Check it

`latih check` sends five callbacks at once, so start the server with more than one worker:

<!-- doc: background http://127.0.0.1:3000 -->
```sh
PHP_CLI_SERVER_WORKERS=6 php artisan serve --port=3000 --no-reload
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

Something failed? See [Fix a failed check](fix-failed-checks.md). The code there is JavaScript, but the mistakes are the same.

To pay an order yourself, keep your app running and follow [step 8 of the Express guide](express.md#8-pay-an-order-yourself). Its commands work here too.

<!-- doc: stop -->
## Before you go live

- `LATIH_TEST_ROUTES` is not set in production, and `/latih/create` answers 404 there.
- The keys, the client ID and the address come from your provider.
- The [scheduler](https://laravel.com/docs/scheduling) runs `reconcile` for unpaid orders, for example every five minutes.
- The library is installed from a fixed version, not from a folder on your computer.
- Your provider's own sandbox has been tested too. Passing here is not a certification.

Next: [run the check on every push](github-actions.md).
