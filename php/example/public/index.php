<?php

// A small shop that receives Latih's callbacks for QRIS and virtual accounts.
// TEST CODE: the /latih routes make orders without a login.

declare(strict_types=1);

use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Response;
use Straventa\LatihSnap\Snap;
use Straventa\LatihSnap\TokenVerifier;
use Straventa\LatihSnap\Verifier;

require __DIR__ . '/../../vendor/autoload.php';
require __DIR__ . '/../src/Shop.php';
require __DIR__ . '/../src/Provider.php';

ini_set('display_errors', '0');

$setting = static fn (string $name, string $default): string => getenv($name) ?: $default;
$keys = $setting('LATIH_DIR', '.latih');
$file = static fn (string $name): string => trim((string) file_get_contents("$keys/$name"));
$data = $setting('APP_DATA', sys_get_temp_dir());
$hmac = $setting('LATIH_SIGNING', 'rsa') === 'hmac';

$path = $_SERVER['REQUEST_URI'];
$route = explode('?', $path)[0];
$body = (string) file_get_contents('php://input', length: 65537);

/** The service code and the fields that decide a credit, for each callback. */
$callbacks = [
    '/v1.0/qr/qr-mpm-notify' => ['52', static fn (array $paid): array => [
        $paid['originalPartnerReferenceNo'] ?? null,
        $paid['originalReferenceNo'] ?? null,
        $paid['latestTransactionStatus'] ?? null,
        $paid['amount'] ?? null,
    ]],
    // A payment notice is only sent for money received.
    '/v1.0/transfer-va/payment' => ['25', static fn (array $paid): array => [
        $paid['trxId'] ?? null,
        $paid['virtualAccountNo'] ?? null,
        '00',
        $paid['paidAmount'] ?? null,
    ]],
];

try {
    if ($_SERVER['REQUEST_METHOD'] !== 'POST' || strlen($body) > 65536) {
        http_response_code(404);
        exit;
    }
    $shop = new Shop("$data/shop.sqlite");
    $provider = static fn (): Provider => new Provider(
        $setting('LATIH_URL', 'http://127.0.0.1:8520'),
        $file('client_id'),
        $file('client_secret'),
        $file('app_private.pem'),
        "$data/provider-token.json",
    );

    if (isset($callbacks[$route])) {
        [$service, $read] = $callbacks[$route];
        callback($shop, $service, $read, $hmac, $file, $path, $body)->send();
    } elseif ($route === '/v1.0/access-token/b2b') {
        giveToken($shop, $file)->send();
    } elseif (in_array($route, ['/latih/create', '/latih/probe', '/latih/reconcile'], true)) {
        [$status, $answer] = testRoute($route, json_decode($body, true) ?? [], $shop, $provider);
        http_response_code($status);
        header('Content-Type: application/json');
        echo json_encode($answer);
    } else {
        http_response_code(404);
    }
} catch (Throwable $e) {
    // The message only: a request can hold a token.
    error_log("$route: {$e->getMessage()}");
    $service = $callbacks[$route][0] ?? ($route === '/v1.0/access-token/b2b' ? '73' : '00');
    Response::reject($service, Reason::InternalError)->send();
}

function callback(
    Shop $shop,
    string $service,
    Closure $read,
    bool $hmac,
    Closure $file,
    string $path,
    string $body,
): Response {
    $headers = getallheaders();
    try {
        $verifier = $hmac
            ? Verifier::hmac($file('client_secret'))
            : Verifier::rsa($file('provider_public.pem'));
        $verified = $verifier->verify($_SERVER['REQUEST_METHOD'], $path, $headers, $body);
    } catch (Refused $e) {
        return Response::reject($service, $e->reason);
    }
    // The token is looked up after the signature.
    if ($hmac && !$shop->knowsToken(trim(substr((string) Snap::header($headers, 'Authorization'), 7)))) {
        return Response::reject($service, Reason::InvalidToken);
    }

    // Only the bytes that were signed are read.
    $paid = json_decode($verified->body, true);
    if (!is_array($paid)) {
        return Response::reject($service, Reason::BadRequest);
    }
    [$partner, $reference, $status, $amount] = $read($paid);
    $order = is_string($partner) ? $shop->order($partner) : null;
    if ($order === null || $order['reference'] !== $reference) {
        return Response::reject($service, Reason::TransactionNotFound);
    }
    if ($status === '00') {
        if (($amount['currency'] ?? null) !== 'IDR' || ($amount['value'] ?? null) !== $order['amount']) {
            return Response::reject($service, Reason::InvalidAmount);
        }
        // An order already credited is answered with success again.
        $shop->creditOnce($order['reference']);
    }

    if ($service !== '25') {
        return Response::ack($service);
    }

    return Response::ack($service, ['virtualAccountData' => [
        'partnerServiceId' => $paid['partnerServiceId'] ?? null,
        'customerNo' => $paid['customerNo'] ?? null,
        'virtualAccountNo' => $reference,
        'virtualAccountName' => 'Example Customer',
        'trxId' => $partner,
        'paymentRequestId' => $paid['paymentRequestId'] ?? null,
        'paymentFlagStatus' => '00',
    ]]);
}

/** The provider's request for a token, needed for HMAC callbacks only. */
function giveToken(Shop $shop, Closure $file): Response
{
    try {
        (new TokenVerifier($file('client_id'), $file('provider_public.pem')))->verifyTokenRequest(getallheaders());
    } catch (Refused $e) {
        return Response::reject('73', $e->reason);
    }
    $token = bin2hex(random_bytes(24));
    $shop->keepToken($token, time() + 900);

    return Response::ack('73', ['accessToken' => $token, 'tokenType' => 'Bearer', 'expiresIn' => '900']);
}

/**
 * The routes `latih check` needs. Never have them in a production build.
 *
 * @return array{int, array<string, mixed>}
 */
function testRoute(string $route, array $input, Shop $shop, Closure $provider): array
{
    if ($route === '/latih/create') {
        return create((string) ($input['product'] ?? ''), $shop, $provider());
    }
    $order = $shop->order((string) ($input['partnerReferenceNo'] ?? ''));
    if ($order === null) {
        return [404, ['error' => 'unknown order']];
    }
    if ($route === '/latih/probe') {
        return [200, ['credits' => $shop->credits($order['reference'])]];
    }
    if (paidAtProvider($order, $provider())) {
        $shop->creditOnce($order['reference']);
    }

    return [200, []];
}

/** @return array{int, array<string, mixed>} */
function create(string $product, Shop $shop, Provider $provider): array
{
    $partner = 'order-' . bin2hex(random_bytes(8));
    $amount = ['value' => '10000.00', 'currency' => 'IDR'];
    if ($product === 'qris') {
        $reference = $provider->call('/v1.0/qr/qr-mpm-generate', [
            'partnerReferenceNo' => $partner,
            'amount' => $amount,
            'merchantId' => 'EXAMPLE',
        ])['referenceNo'];
    } elseif ($product === 'va') {
        $reference = $provider->call('/v1.0/transfer-va/create-va', [
            'partnerServiceId' => '   12345',
            'virtualAccountName' => 'Example Customer',
            'trxId' => $partner,
            'totalAmount' => $amount,
            'virtualAccountTrxType' => 'C',
        ])['virtualAccountData']['virtualAccountNo'];
    } else {
        return [400, ['error' => 'this example has qris and va']];
    }
    $shop->add($partner, $product, $reference, $amount['value']);

    return [200, ['partnerReferenceNo' => $partner, 'referenceNo' => $reference, 'amount' => $amount['value']]];
}

/** Asks the provider whether an order was paid. */
function paidAtProvider(array $order, Provider $provider): bool
{
    $reference = $order['reference'];
    if ($order['product'] === 'va') {
        $answer = $provider->call('/v1.0/transfer-va/status', [
            'partnerServiceId' => substr($reference, 0, 8),
            'customerNo' => substr($reference, 8),
            'virtualAccountNo' => $reference,
        ]);

        return ($answer['virtualAccountData']['paymentFlagStatus'] ?? null) === '00';
    }
    $answer = $provider->call('/v1.0/qr/qr-mpm-query', ['originalReferenceNo' => $reference, 'serviceCode' => '47']);

    return ($answer['latestTransactionStatus'] ?? null) === '00';
}
