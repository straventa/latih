<?php

declare(strict_types=1);

namespace Straventa\LatihSnap\Tests;

use PHPUnit\Framework\TestCase;
use Straventa\LatihSnap\KeyError;
use Straventa\LatihSnap\KeyProblem;
use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\TestCallback;
use Straventa\LatihSnap\TokenVerifier;
use Straventa\LatihSnap\Verifier;

final class HostileTest extends TestCase
{
    private static function key(string $file): string
    {
        return file_get_contents(__DIR__ . "/../../spec/keys/$file");
    }

    /** @param array<array-key, mixed> $headers */
    private static function reason(array $headers, string $body = '{}', bool $hmac = false): Reason
    {
        $verifier = $hmac
            ? Verifier::hmac(self::key('hmac-secret.txt'))
            : Verifier::rsa(self::key('rsa-public.pem'));
        try {
            $verifier->verify('POST', '/x', $headers, $body);
        } catch (Refused $e) {
            return $e->reason;
        }
        self::fail('accepted');
    }

    public function testARepeatedSignedHeaderIsRefused(): void
    {
        $good = TestCallback::signed('/x', '{}', self::key('hmac-secret.txt'), 'token')->headers;
        foreach (['X-SIGNATURE', 'X-TIMESTAMP', 'Authorization'] as $name) {
            $twice = [$name => [$good[$name], $good[$name]]] + $good;
            self::assertSame(Reason::RepeatedHeader, self::reason($twice, '{}', true), $name);
            $otherCase = $good + [strtolower($name) => $good[$name]];
            self::assertSame(Reason::RepeatedHeader, self::reason($otherCase, '{}', true), $name);
        }
        $joined = ['X-SIGNATURE' => $good['X-SIGNATURE'] . ', ' . $good['X-SIGNATURE']] + $good;
        self::assertSame(Reason::RepeatedHeader, self::reason($joined, '{}', true));
    }

    public function testOddHeadersGiveAReason(): void
    {
        $time = ['X-TIMESTAMP' => '2026-01-15T10:00:00+07:00'];
        foreach ([null, 5, true, [], [[]], '', '   '] as $value) {
            self::assertSame(Reason::MissingSignature, self::reason(['X-SIGNATURE' => $value] + $time));
        }
        foreach (['%%%', 'QQ', "QUJD\n", 'QR==', "\0", "\xff\xfe", str_repeat('A', 1 << 20)] as $value) {
            self::assertSame(Reason::BadSignature, self::reason(['X-SIGNATURE' => $value] + $time));
        }
        self::assertSame(Reason::MissingSignature, self::reason([0 => 'x', 1 => ['y']]));
    }

    public function testRandomBytesNeverCrash(): void
    {
        mt_srand(1);
        $alphabet = ['{', '}', '"', '\\', ' ', "\n", 'a', ':', '2', '-', 'T', '+', "\0", "\xff"];
        $junk = static function () use ($alphabet): string {
            $text = '';
            for ($i = mt_rand(0, 40); $i > 0; $i--) {
                $text .= $alphabet[mt_rand(0, count($alphabet) - 1)];
            }

            return $text;
        };
        $tokens = new TokenVerifier('c', self::key('rsa-public.pem'));
        for ($i = 0; $i < 500; $i++) {
            // A good time in every other round, to reach the checks after it.
            $time = $i % 2 === 0 ? '2026-01-15T10:00:00+07:00' : $junk();
            $headers = ['X-SIGNATURE' => 'QUJD', 'X-TIMESTAMP' => $time, 'Authorization' => $junk()];
            self::assertInstanceOf(Reason::class, self::reason($headers, $junk(), $i % 4 < 2));
            try {
                $tokens->verifyTokenRequest(['X-CLIENT-KEY' => 'c'] + $headers);
                self::fail('accepted');
            } catch (Refused) {
            }
        }
    }

    public function testALargeBodyIsHandled(): void
    {
        $headers = ['X-SIGNATURE' => 'QUJD', 'X-TIMESTAMP' => '2026-01-15T10:00:00+07:00'];
        $body = '{"a":"' . str_repeat('\\"x ', 500000) . '"}';
        self::assertSame(Reason::BadSignature, self::reason($headers, $body));
        self::assertSame(Reason::MalformedBody, self::reason($headers, substr($body, 0, -2)));
        self::assertSame(Reason::MalformedBody, self::reason($headers, '"\\'));
    }

    public function testUnsafeKeysAreRefused(): void
    {
        $short = openssl_pkey_new(['private_key_bits' => 1024, 'private_key_type' => OPENSSL_KEYTYPE_RSA]);
        openssl_pkey_export($short, $shortPrivate);
        $shortPublic = openssl_pkey_get_details($short)['key'];
        $ec = openssl_pkey_new(['curve_name' => 'prime256v1', 'private_key_type' => OPENSSL_KEYTYPE_EC]);
        $public = self::key('rsa-public.pem');

        $cases = [
            [fn () => Verifier::rsa(''), KeyProblem::PublicKey],
            [fn () => Verifier::rsa('file://' . __DIR__ . '/../../spec/keys/rsa-public.pem'), KeyProblem::PublicKey],
            [fn () => Verifier::rsa(self::key('rsa-private.pem')), KeyProblem::PublicKey],
            [fn () => Verifier::rsa(openssl_pkey_get_details($ec)['key']), KeyProblem::PublicKey],
            [fn () => Verifier::rsa($shortPublic), KeyProblem::TooShort],
            [fn () => Verifier::rsa($public, $shortPublic), KeyProblem::TooShort],
            [fn () => new TokenVerifier('c', $shortPublic), KeyProblem::TooShort],
            [fn () => Signer::signTokenRequest('c', $shortPrivate), KeyProblem::TooShort],
            [fn () => Signer::signTokenRequest('c', $public), KeyProblem::PrivateKey],
            [fn () => Verifier::hmac(''), KeyProblem::BlankSecret],
            [fn () => Verifier::hmac('ok-secret', ' '), KeyProblem::BlankSecret],
            [fn () => Verifier::hmac($public), KeyProblem::SecretIsPem],
            [fn () => Signer::signTransaction('POST', '/x', '{}', $public, 'token'), KeyProblem::SecretIsPem],
        ];
        foreach ($cases as $i => [$use, $problem]) {
            try {
                $use();
                self::fail("case $i was accepted");
            } catch (KeyError $e) {
                self::assertSame($problem, $e->problem, "case $i");
            }
        }
    }

    public function testSigningRefusesABlankAccessToken(): void
    {
        foreach (['', '  '] as $token) {
            try {
                Signer::signTransaction('POST', '/x', '{}', 'ok-secret', $token);
                self::fail('accepted');
            } catch (\InvalidArgumentException $e) {
                self::assertStringNotContainsString('ok-secret', $e->getMessage());
            }
        }
    }

    public function testSecretsDoNotShowInDumpsOrTraces(): void
    {
        $secret = 'very-private-secret-value';
        $dump = print_r(Verifier::hmac($secret), true);
        self::assertStringNotContainsString($secret, $dump);

        ini_set('zend.exception_ignore_args', '0');
        try {
            Signer::signTransaction('POST', '/x', '"', $secret, 'private-token-value');
            self::fail('accepted');
        } catch (Refused $e) {
            $trace = print_r($e->getTrace(), true) . $e;
            self::assertStringNotContainsString($secret, $trace);
            self::assertStringNotContainsString('private-token-value', $trace);
        }
    }
}
