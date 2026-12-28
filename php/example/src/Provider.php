<?php

// The calls from the shop to the provider.

declare(strict_types=1);

use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\TokenCache;

final class Provider
{
    private readonly TokenCache $tokens;

    public function __construct(
        private readonly string $url,
        private readonly string $clientId,
        #[\SensitiveParameter] private readonly string $clientSecret,
        #[\SensitiveParameter] string $privateKey,
        string $tokenFile,
    ) {
        $this->tokens = new TokenCache(function () use ($clientId, $privateKey): array {
            $headers = Signer::signTokenRequest($clientId, $privateKey);
            $answer = $this->post('/v1.0/access-token/b2b', '{"grantType":"client_credentials"}', $headers);

            return $this->successful($answer);
        }, $tokenFile, "$clientId $url");
    }

    /**
     * A signed call. A token the provider no longer knows is replaced once.
     *
     * @param array<string, mixed> $fields
     * @return array<string, mixed>
     */
    public function call(string $path, array $fields): array
    {
        $body = json_encode($fields, JSON_THROW_ON_ERROR);
        for ($again = false;; $again = true) {
            $token = $this->tokens->get();
            $headers = Signer::signTransaction('POST', $path, $body, $this->clientSecret, $token) + [
                'X-PARTNER-ID' => $this->clientId,
                'X-EXTERNAL-ID' => (string) random_int(1, PHP_INT_MAX),
                'CHANNEL-ID' => '95221',
            ];
            $answer = $this->post($path, $body, $headers);
            // 401, any service, case 01: the token is not valid. `latih check`
            // forgets tokens each time it starts.
            if ($again || preg_match('/\A401\d\d01\z/', (string) ($answer['responseCode'] ?? '')) !== 1) {
                return $this->successful($answer);
            }
            $this->tokens->forget($token);
        }
    }

    /**
     * @param array<string, string> $headers
     * @return array<string, mixed>
     */
    private function post(string $path, string $body, #[\SensitiveParameter] array $headers): array
    {
        $lines = "Content-Type: application/json\r\n";
        foreach ($headers as $name => $value) {
            $lines .= "$name: $value\r\n";
        }
        $reply = @file_get_contents($this->url . $path, false, stream_context_create(['http' => [
            'method' => 'POST',
            'header' => $lines,
            'content' => $body,
            'timeout' => 5,
            'follow_location' => 0,
            'ignore_errors' => true,
        ]]));
        $answer = $reply === false ? null : json_decode($reply, true);

        return is_array($answer) ? $answer : throw new RuntimeException("the provider did not answer $path");
    }

    /**
     * @param array<string, mixed> $answer
     * @return array<string, mixed>
     */
    private function successful(array $answer): array
    {
        $code = (string) ($answer['responseCode'] ?? '');

        return str_starts_with($code, '2') ? $answer : throw new RuntimeException("the provider answered $code");
    }
}
