<?php

declare(strict_types=1);

namespace Straventa\LatihSnap\Tests;

use PHPUnit\Framework\TestCase;
use Straventa\LatihSnap\Key;
use Straventa\LatihSnap\KeyError;
use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Response;
use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\Snap;
use Straventa\LatihSnap\TokenVerifier;
use Straventa\LatihSnap\Verifier;

/** Runs every case in spec/vectors.json. */
final class VectorsTest extends TestCase
{
    private const SPEC = __DIR__ . '/../../spec';

    /** @return list<array<string, mixed>> */
    private static function cases(string $section): array
    {
        $all = json_decode(file_get_contents(self::SPEC . '/vectors.json'), true, 512, JSON_THROW_ON_ERROR);
        self::assertNotEmpty($all[$section]);

        return $all[$section];
    }

    private static function key(string $file): string
    {
        return file_get_contents(self::SPEC . "/keys/$file");
    }

    private static function verifier(string $mode, bool $hasNext): Verifier
    {
        return $mode === 'hmac'
            ? Verifier::hmac(self::key('hmac-secret.txt'), $hasNext ? self::key('hmac-next-secret.txt') : null)
            : Verifier::rsa(self::key('rsa-public.pem'), $hasNext ? self::key('rsa-next-public.pem') : null);
    }

    public function testEverySectionIsRun(): void
    {
        $all = json_decode(file_get_contents(self::SPEC . '/vectors.json'), true);
        self::assertSame(
            ['minify', 'signatures', 'token_requests', 'callbacks', 'explain', 'secrets'],
            array_keys($all),
        );
    }

    public function testMinify(): void
    {
        foreach (self::cases('minify') as $case) {
            $small = Snap::minify($case['body']);
            self::assertSame($case['minified'], $small, $case['name']);
            self::assertSame($case['sha256'], $small === null ? null : hash('sha256', $small), $case['name']);
        }
    }

    public function testSignatures(): void
    {
        foreach (self::cases('signatures') as $case) {
            $name = $case['name'];
            $time = $case['timestamp'];
            if ($case['kind'] === 'token') {
                $string = Snap::tokenStringToSign($case['client_id'], $time);
                $signed = Signer::signTokenRequest($case['client_id'], self::key('rsa-private.pem'), $time);
                try {
                    (new TokenVerifier($case['client_id'], self::key('rsa-public.pem')))->verifyTokenRequest(
                        ['X-CLIENT-KEY' => $case['client_id'], 'X-TIMESTAMP' => $time, 'X-SIGNATURE' => $case['signature']],
                        Snap::unixSeconds($time),
                    );
                    $valid = true;
                } catch (Refused) {
                    $valid = false;
                }
            } else {
                $hmac = $case['kind'] === 'symmetric';
                $token = $hmac ? $case['access_token'] : null;
                $string = Snap::stringToSign($case['method'], $case['path'], $case['body'], $time, $token);
                $key = self::key($hmac ? 'hmac-secret.txt' : 'rsa-private.pem');
                $signed = Signer::signTransaction($case['method'], $case['path'], $case['body'], $key, $token, $time);
                try {
                    self::verifier($hmac ? 'hmac' : 'rsa', false)->verify($case['method'], $case['path'], [
                        'X-SIGNATURE' => $case['signature'],
                        'X-TIMESTAMP' => $time,
                        'Authorization' => "Bearer $token",
                    ], $case['body']);
                    $valid = true;
                } catch (Refused) {
                    $valid = false;
                }
            }
            self::assertSame($case['string_to_sign'], $string, $name);
            self::assertSame($case['valid'], $valid, $name);
            self::assertSame($case['valid'], $signed['X-SIGNATURE'] === $case['signature'], $name);
        }
    }

    public function testTokenRequests(): void
    {
        foreach (self::cases('token_requests') as $case) {
            $verifier = new TokenVerifier(
                $case['expected_client_id'] ?? $case['client_id'],
                self::key('rsa-public.pem'),
                $case['has_next'] ? self::key('rsa-next-public.pem') : null,
            );
            $headers = array_filter([
                'x-client-key' => $case['client_id'],
                'x-timestamp' => $case['timestamp'],
                'x-signature' => $case['signature'],
            ], fn (?string $value) => $value !== null);
            try {
                $got = $verifier->verifyTokenRequest($headers, $case['now'])->name;
            } catch (Refused $e) {
                $got = $e->reason->name;
            }
            self::assertSame($case['expect'], $got, $case['name']);
        }
    }

    public function testCallbacks(): void
    {
        foreach (self::cases('callbacks') as $case) {
            $headers = array_filter([
                'X-Signature' => $case['signature'],
                'X-Timestamp' => $case['timestamp'],
                'Authorization' => $case['authorization'],
            ], fn (?string $value) => $value !== null);
            $matched = null;
            try {
                $verified = self::verifier($case['mode'], $case['has_next'])
                    ->verify($case['method'], $case['path'], $headers, $case['body']);
                $got = $verified->key->name;
                $matched = $verified->body;
            } catch (Refused $e) {
                $got = $e->reason->name;
            }
            self::assertSame($case['expect'], $got, $case['name']);
            self::assertSame($case['matched_body'], $matched, $case['name']);
        }
    }

    /**
     * The library does not diagnose a wrong signature; `latih explain` does.
     * Each of these cases must still be accepted or refused correctly: only a
     * right signature, over the minified or the received bytes, is accepted.
     */
    public function testExplainCasesAreAcceptedOrRefused(): void
    {
        foreach (self::cases('explain') as $case) {
            $headers = [
                'X-SIGNATURE' => $case['signature'],
                'X-TIMESTAMP' => $case['timestamp'],
                'Authorization' => 'Bearer ' . ($case['access_token'] ?? ''),
                'X-CLIENT-KEY' => $case['client_id'] ?? '',
            ];
            try {
                if ($case['kind'] === 'token') {
                    (new TokenVerifier($case['client_id'], self::key('rsa-public.pem')))
                        ->verifyTokenRequest($headers, Snap::unixSeconds($case['timestamp']));
                } else {
                    self::verifier($case['key'] === 'hmac' ? 'hmac' : 'rsa', false)
                        ->verify($case['method'], $case['path'], $headers, $case['body']);
                }
                $got = 'accepted';
            } catch (Refused) {
                $got = 'refused';
            }
            $right = in_array($case['expect'], ['Valid', 'BodyNotMinified'], true);
            self::assertSame($right ? 'accepted' : 'refused', $got, $case['name']);
        }
    }

    public function testSecrets(): void
    {
        foreach (self::cases('secrets') as $case) {
            try {
                Key::secret($case['secret']);
                $got = 'Ok';
            } catch (KeyError $e) {
                $got = $e->problem->name;
            }
            self::assertSame($case['expect'], $got, $case['name']);
        }
    }

    /** Every case in spec/replies.json: the answer that refuses a callback. */
    public function testReplies(): void
    {
        $cases = json_decode(file_get_contents(self::SPEC . '/replies.json'), true, 512, JSON_THROW_ON_ERROR);
        self::assertNotEmpty($cases);
        // Names that differ in this library.
        $names = ['NotFound' => 'TransactionNotFound', 'Internal' => 'InternalError'];
        foreach ($cases as $case) {
            $name = $names[$case['reason']] ?? $case['reason'];
            $response = Response::reject($case['service'], constant(Reason::class . "::$name"));
            self::assertSame($case['status'], $response->status, $name);
            self::assertSame($case['responseCode'], json_decode($response->body, true)['responseCode'], $name);
        }
    }
}
