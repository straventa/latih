<?php

// Runs one PHP SDK in a container. Usage: php driver.php <sdk>
// Reads /bridge/input.json and writes what happened to /bridge/result.json.

declare(strict_types=1);

$input = json_decode(file_get_contents('/bridge/input.json'), true);
$keys = $input['keys'];
$amount = ['value' => '10000.00', 'currency' => 'IDR'];
$serial = 0;
$unique = function () use (&$serial): string {
    return time() . (++$serial);
};
$va = function () use ($unique, $amount): array {
    $customerNo = $unique();

    return [
        'partnerServiceId' => '   12345', 'customerNo' => $customerNo, 'virtualAccountNo' => "   12345$customerNo",
        'virtualAccountName' => 'Interop Customer', 'trxId' => $unique(), 'totalAmount' => $amount,
    ];
};
$result = [];

if ($argv[1] === 'midtrans') {
    foreach (['SnapBi', 'SnapBiApiRequestor', 'SnapBiConfig'] as $class) {
        require "/sdk/vendor/midtrans-php/SnapBi/$class.php";
    }
    \SnapBi\SnapBiConfig::$snapBiClientId = $keys['clientId'];
    \SnapBi\SnapBiConfig::$snapBiPrivateKey = $keys['privateKey'];
    \SnapBi\SnapBiConfig::$snapBiClientSecret = $keys['clientSecret'];
    \SnapBi\SnapBiConfig::$snapBiPartnerId = $keys['clientId'];
    \SnapBi\SnapBiConfig::$snapBiChannelId = '12345';
    \SnapBi\SnapBiConfig::$snapBiPublicKey = $keys['providerKey'];

    // Its own token call names the field grant_type; the documents say grantType.
    $result['token'] = \SnapBi\SnapBi::va()->getAccessToken()->responseCode;
    // So the token is fetched here, signed by the SDK, and handed to it.
    $time = date('c');
    $curl = curl_init('http://127.0.0.1:41280/v1.0/access-token/b2b');
    curl_setopt_array($curl, [
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_POSTFIELDS => '{"grantType":"client_credentials"}',
        CURLOPT_HTTPHEADER => [
            'Content-Type: application/json', "X-TIMESTAMP: $time", "X-CLIENT-KEY: {$keys['clientId']}",
            'X-SIGNATURE: ' . \SnapBi\SnapBi::getAsymmetricSignatureSha256WithRsa($keys['clientId'], $time, $keys['privateKey']),
        ],
    ]);
    $token = json_decode(curl_exec($curl));
    $create = function (string $method, array $body) use ($token, $unique) {
        return \SnapBi\SnapBi::$method()->withAccessToken($token->accessToken)->withTimeStamp(date('c'))
            ->withBody($body)->createPayment($unique())->responseCode;
    };
    $result['va create'] = $create('va', $va());
    $result['qris create'] = $create('qris', ['partnerReferenceNo' => $unique(), 'amount' => $amount, 'merchantId' => 'INTEROP']);
    $wallet = ['partnerReferenceNo' => $unique(), 'amount' => $amount, 'merchantId' => 'INTEROP'];
    $result['ewallet create'] = $create('directDebit', $wallet);
    // It signs the body with plain "/" and sends it as "\/".
    $wallet['partnerReferenceNo'] = $unique();
    $wallet['urlParams'] = [['url' => 'http://127.0.0.1/return', 'type' => 'PAY_RETURN', 'isDeeplink' => 'N']];
    $result['ewallet create with a URL'] = $create('directDebit', $wallet);

    foreach ($input['callbacks'] as $product => $callback) {
        $verified = fn (string $body): bool => \SnapBi\SnapBi::notification()
            ->withBody(json_decode($body, false))->withSignature($callback['headers']['x-signature'])
            ->withTimeStamp($callback['headers']['x-timestamp'])->withNotificationUrlPath($callback['path'])
            ->isWebhookNotificationVerified();
        $result["$product callback"] = $verified($callback['body']);
        $result["$product callback, changed body"] = $verified(str_replace('IDR', 'USD', $callback['body']));
    }
}

if ($argv[1] === 'winpay') {
    require '/sdk/vendor/winpay-core/src/Exceptions/WinpayException.php';
    require '/sdk/vendor/winpay-core/src/Signature/Signer.php';
    $signer = new \Winpay\Core\Signature\Signer($keys['privateKey']);
    $send = function (string $path, array $body) use ($signer, $keys, $unique): string {
        $time = date('c');
        $headers = [
            'Content-Type: application/json', "X-TIMESTAMP: $time", "X-PARTNER-ID: {$keys['clientId']}",
            'X-SIGNATURE: ' . $signer->sign('POST', $path, $body, $time), 'X-EXTERNAL-ID: ' . $unique(), 'CHANNEL-ID: 95221',
        ];
        $curl = curl_init("http://127.0.0.1:41280$path");
        curl_setopt_array($curl, [
            CURLOPT_RETURNTRANSFER => true, CURLOPT_HTTPHEADER => $headers,
            CURLOPT_POSTFIELDS => json_encode($body, JSON_UNESCAPED_SLASHES),
        ]);

        return json_decode(curl_exec($curl), true)['responseCode'];
    };
    $result['va create'] = $send('/v1.0/transfer-va/create-va', $va());
    $result['qris create'] = $send('/v1.0/qr/qr-mpm-generate', ['partnerReferenceNo' => $unique(), 'amount' => $amount]);

    foreach ($input['callbacks'] as $product => $callback) {
        $verified = fn (string $body): bool => \Winpay\Core\Signature\Signer::verify(
            $callback['headers']['x-signature'], 'POST', $callback['path'], json_decode($body, true),
            $callback['headers']['x-timestamp'], $keys['providerKey'],
        );
        $result["$product callback"] = $verified($callback['body']);
        $result["$product callback, changed body"] = $verified(str_replace('IDR', 'USD', $callback['body']));
    }
}

file_put_contents('/bridge/result.json', json_encode($result));
