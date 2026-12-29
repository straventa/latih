<?php

declare(strict_types=1);

namespace Straventa\LatihSnap\Tests;

use PHPUnit\Framework\TestCase;
use Straventa\LatihSnap\KeyError;
use Straventa\LatihSnap\KeyProblem;
use Straventa\LatihSnap\KeySlot;
use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Response;
use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\Snap;
use Straventa\LatihSnap\TestCallback;
use Straventa\LatihSnap\TokenVerifier;
use Straventa\LatihSnap\Verifier;

/** Cases every Latih library is tested with, beyond the shared vectors. */
final class CasesTest extends TestCase
{
    private const PATH = '/notify?x=1&y=2';
    private const TIME = '2026-01-15T10:00:00+07:00';
    private const NOW = 1768446000;

    private static function key(string $file): string
    {
        return file_get_contents(__DIR__ . "/../../spec/keys/$file");
    }

    /** @return list<array{string, Verifier, string, ?string}> name, verifier, key, access token */
    private static function modes(): array
    {
        return [
            ['hmac', Verifier::hmac(self::key('hmac-secret.txt')), self::key('hmac-secret.txt'), 'tok'],
            ['rsa', Verifier::rsa(self::key('rsa-public.pem')), self::key('rsa-private.pem'), null],
        ];
    }

    /** @param array<array-key, mixed> $headers */
    private static function outcome(
        Verifier $verifier,
        array $headers,
        string $body,
        string $path = self::PATH,
        string $method = 'POST',
    ): string {
        try {
            $verifier->verify($method, $path, $headers, $body);
        } catch (Refused $e) {
            return $e->reason->name;
        }

        return 'Ok';
    }

    public function testUnicodeEscapesAndBigNumbersAreSignedByteForByte(): void
    {
        $small = '{"":"","name":"Budi é 漢 🎉","note":"a \\"b\\" \\\\ \\u00e9 \\/ {  }","amount":12345678901234567890.00,"n":1E400}';
        $spaced = "{\r\n\t" . substr($small, 1, -1) . "\n} ";
        foreach (self::modes() as [$mode, $verifier, $key, $token]) {
            $headers = TestCallback::signed(self::PATH, $small, $key, $token)->headers;
            self::assertSame($small, $verifier->verify('POST', self::PATH, $headers, $spaced)->body, $mode);
            // The same JSON value, written another way.
            $changes = ['890.00' => '890.0', '\\u00e9' => 'é', '\\/' => '/', '1E400' => '1e400', '{  }' => '{ }'];
            foreach ($changes as $from => $to) {
                $body = str_replace($from, $to, $small);
                self::assertSame('BadSignature', self::outcome($verifier, $headers, $body), "$mode $to");
            }
        }
    }

    public function testAnEmptyBodyAndALargeOne(): void
    {
        $large = '{"a":[' . str_repeat('1,', 1 << 18) . '1]}';
        foreach (self::modes() as [$mode, $verifier, $key, $token]) {
            $headers = TestCallback::signed(self::PATH, '', $key, $token)->headers;
            self::assertSame('Ok', self::outcome($verifier, $headers, ''), $mode);
            self::assertSame('', $verifier->verify('POST', self::PATH, $headers, " \r\n")->body, $mode);
            self::assertSame('BadSignature', self::outcome($verifier, $headers, '{}'), $mode);
            $headers = TestCallback::signed(self::PATH, $large, $key, $token)->headers;
            $spaced = str_replace(',', ', ', $large);
            self::assertSame($large, $verifier->verify('POST', self::PATH, $headers, $spaced)->body, $mode);
        }
    }

    public function testThePathAndMethodAreSignedAsReceived(): void
    {
        foreach (self::modes() as [$mode, $verifier, $key, $token]) {
            $headers = TestCallback::signed(self::PATH, '{}', $key, $token)->headers;
            $paths = [
                '/notify', '/notify?y=2&x=1', '/notify/?x=1&y=2', '//notify?x=1&y=2',
                '/./notify?x=1&y=2', '/a/../notify?x=1&y=2', '/%6Eotify?x=1&y=2', '/NOTIFY?x=1&y=2',
                '/notify?x=1&y=2#f', 'http://localhost/notify?x=1&y=2',
            ];
            foreach ($paths as $path) {
                self::assertSame('BadSignature', self::outcome($verifier, $headers, '{}', $path), "$mode $path");
            }
            self::assertSame('BadSignature', self::outcome($verifier, $headers, '{}', self::PATH, 'post'), $mode);
        }
    }

    public function testASignatureOfAnotherAlgorithmIsRefused(): void
    {
        [[, $hmac, $secret], [, $rsa, $private]] = self::modes();
        $withToken = Snap::stringToSign('POST', self::PATH, '{}', self::TIME, 'tok');
        $without = Snap::stringToSign('POST', self::PATH, '{}', self::TIME);
        $sign = static function (string $string, int $algorithm) use ($private): string {
            openssl_sign($string, $signature, $private, $algorithm);

            return base64_encode($signature);
        };
        $cases = [
            [$hmac, base64_encode(hash_hmac('sha256', $withToken, $secret, true))],
            [$hmac, hash_hmac('sha512', $withToken, $secret)],
            [$hmac, $sign($withToken, OPENSSL_ALGO_SHA256)],
            [$rsa, $sign($without, OPENSSL_ALGO_SHA512)],
            [$rsa, base64_encode(hash_hmac('sha512', $without, self::key('rsa-public.pem'), true))],
        ];
        foreach ($cases as $i => [$verifier, $signature]) {
            $headers = ['X-SIGNATURE' => $signature, 'X-TIMESTAMP' => self::TIME, 'Authorization' => 'Bearer tok'];
            self::assertSame('BadSignature', self::outcome($verifier, $headers, '{}'), "case $i");
        }
    }

    public function testBase64WrittenAnotherWayIsRefused(): void
    {
        foreach (self::modes() as [$mode, $verifier, $key, $token]) {
            $headers = TestCallback::signed(self::PATH, '{}', $key, $token)->headers;
            $right = $headers['X-SIGNATURE'];
            $others = [
                rtrim(strtr($right, '+/', '-_'), '='),
                "$right\n",
                substr($right, 0, 8) . ' ' . substr($right, 8),
                substr($right, 0, -4),
                "{$right}AAAA",
                $right . $right,
            ];
            foreach ($others as $signature) {
                $changed = ['X-SIGNATURE' => $signature] + $headers;
                self::assertSame('BadSignature', self::outcome($verifier, $changed, '{}'), "$mode $signature");
            }
        }
    }

    public function testTheAuthorizationHeader(): void
    {
        [[, $verifier, $secret]] = self::modes();
        $headers = TestCallback::signed(self::PATH, '{}', $secret, 'tok')->headers;
        foreach (['bearer tok', 'BEARER  tok '] as $value) {
            $changed = ['Authorization' => $value] + $headers;
            self::assertSame('tok', $verifier->verify('POST', self::PATH, $changed, '{}')->accessToken, $value);
        }
        foreach (['', '  ', 'Bearer', 'Bearer   ', 'Bearertok', 'Basic tok', 'xBearer tok', 'Basic Bearer tok', 'tok', 'Bearer a:tok', 'Bearer :tok'] as $value) {
            $changed = ['Authorization' => $value] + $headers;
            self::assertSame('MissingToken', self::outcome($verifier, $changed, '{}'), $value);
        }
        $changed = ['Authorization' => 'Bearer tok2'] + $headers;
        self::assertSame('BadSignature', self::outcome($verifier, $changed, '{}'));
    }

    public function testATokenRequestCountsTheOffsetAndTakesOneExactClientId(): void
    {
        $tokens = new TokenVerifier('client-1', self::key('rsa-public.pem'));
        $at = static function (string $time, string $clientId = 'client-1', array $more = []) use ($tokens): string {
            $headers = $more + Signer::signTokenRequest($clientId, self::key('rsa-private.pem'), $time);
            try {
                return $tokens->verifyTokenRequest($headers, self::NOW)->name;
            } catch (Refused $e) {
                return $e->reason->name;
            }
        };
        foreach ([
            '2026-01-15T03:00:00Z', '2026-01-14T22:00:00-05:00', '2026-01-15T08:30:00+05:30',
            '2026-01-15T10:00:00.999999999+07:00', '2026-01-15T03:05:00-00:00',
            '2026-01-15T10:04:59+07:00',
            // The last hour, minute and second, and the last offset.
            '2026-01-14T23:59:59-03:00', '2026-01-16T02:59:00+23:59', '2026-01-14T03:01:00-23:59',
        ] as $time) {
            self::assertSame(KeySlot::Current->name, $at($time), $time);
        }
        // Right if the sign of the offset were read the other way.
        self::assertSame('StaleTimestamp', $at('2026-01-14T20:00:00+07:00'));
        self::assertSame('StaleTimestamp', $at('2026-01-15T08:00:00-05:00'));
        self::assertSame('StaleTimestamp', $at('2026-01-15T10:05:01+07:00'));
        foreach ([
            '2026-01-15', '2026-01-15t03:00:00Z', '2026-01-15T03:00:00z', '2026-01-15T10:00:00+0700',
            '2026-01-15T10:00:00+07', '2026-01-15T10:00:00.+07:00', '2026-01-15T10:00:00,5+07:00',
            '2026-01-15T10:00:00+07:00 ', ' 2026-01-15T10:00:00+07:00', "2026-01-15T10:00:00+07:00\n",
            '2026-01-15T10:00:00+24:00', '2026-01-15T10:00:00+07:60', '2026-13-15T03:00:00Z',
            '2026-01-00T03:00:00Z', '2026-04-31T03:00:00Z', '2026-02-29T03:00:00Z', '2100-02-29T03:00:00Z',
            '2026-01-15T24:00:00Z', '2026-01-15T03:60:00Z', '2026-01-15T03:00:60Z', '2026-01-15T3:00:00Z',
            '+2026-01-15T03:00:00Z',
        ] as $time) {
            self::assertSame('MalformedTimestamp', $at($time), $time);
        }
        foreach (['CLIENT-1', 'client-1 ', 'client-10', 'client'] as $clientId) {
            self::assertSame('WrongClientId', $at('2026-01-15T03:00:00Z', $clientId), $clientId);
        }
        foreach (['x-signature', 'x-timestamp', 'x-client-key'] as $name) {
            self::assertSame('RepeatedHeader', $at('2026-01-15T03:00:00Z', 'client-1', [$name => 'x']), $name);
        }
    }

    public function testKeysThatAreJustTooShortOrOfAnotherKind(): void
    {
        $made = openssl_pkey_new(['private_key_bits' => 2047, 'private_key_type' => OPENSSL_KEYTYPE_RSA]);
        openssl_pkey_export($made, $private);
        $details = openssl_pkey_get_details($made);
        self::assertSame(2047, $details['bits']);
        $public = self::key('rsa-public.pem');
        $pkcs1 = str_replace('PUBLIC KEY', 'RSA PUBLIC KEY', $public);
        $cases = [
            [fn () => Verifier::rsa($details['key']), KeyProblem::TooShort],
            [fn () => Signer::signTokenRequest('c', $private), KeyProblem::TooShort],
            [fn () => Verifier::rsa($public, $pkcs1), KeyProblem::PublicKey],
            [fn () => Verifier::rsa("-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----"), KeyProblem::PublicKey],
            [fn () => new TokenVerifier('c', $public, 'nonsense'), KeyProblem::PublicKey],
            [fn () => Signer::signTransaction('POST', '/x', '{}', 'file://' . __FILE__), KeyProblem::PrivateKey],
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

    public function testWhiteSpaceBeforeThePemLineIsNoFault(): void
    {
        self::assertInstanceOf(Verifier::class, Verifier::rsa("\n\n" . self::key('rsa-public.pem')));
    }

    public function testASecretThatOnlyLooksALittleLikeAKeyIsASecret(): void
    {
        // Base64 that reads as DER, and is no key.
        foreach (['MAMCAQE=', 'MAYCAQEEAQE=', 'MAEC', 'MAA=', '===='] as $secret) {
            self::assertInstanceOf(Verifier::class, Verifier::hmac($secret), $secret);
        }
    }

    public function testADumpShowsWhatIsSafeToShow(): void
    {
        $secret = self::key('hmac-secret.txt');
        $dump = print_r(Verifier::hmac($secret, self::key('hmac-next-secret.txt')), true);
        self::assertStringContainsString('[mode] => HMAC', $dump);
        self::assertStringContainsString('[hasNext] => 1', $dump);
        $rsa = print_r(Verifier::rsa(self::key('rsa-public.pem')), true);
        self::assertStringContainsString('[mode] => RSA', $rsa);
        self::assertStringContainsString('[hasNext] => ' . "\n", $rsa);
        $headers = TestCallback::signed('/n', '{"a":1}', $secret, 'tok')->headers;
        $verified = print_r(Verifier::hmac($secret)->verify('POST', '/n', $headers, '{"a":1}'), true);
        self::assertStringContainsString('[body] => {"a":1}', $verified);
        self::assertStringContainsString('[key]', $verified);
    }

    public function testTheServiceCodeAndTheReasonsOwnText(): void
    {
        foreach (['5', '520', '5a', ' 52', "52\n", ''] as $service) {
            try {
                Response::reject($service, Reason::InternalError);
                self::fail("accepted $service");
            } catch (\InvalidArgumentException $e) {
                self::assertSame('the service code is two digits', $e->getMessage());
            }
        }
        $body = json_decode(Response::reject('24', Reason::TransactionNotFound)->body, true);
        self::assertSame(['responseCode' => '4042412', 'responseMessage' => 'invalid bill or virtual account'], $body);
        foreach (Reason::cases() as $reason) {
            self::assertNotSame('', $reason->message(), $reason->name);
            self::assertSame($reason->message(), (new Refused($reason))->getMessage());
        }
    }

    /**
     * send() writes to the web server, so it is run in one: the PHP one, in a
     * second process.
     */
    public function testSendWritesTheStatusHeadersAndBody(): void
    {
        $script = tempnam(sys_get_temp_dir(), 'latih-send');
        file_put_contents($script, sprintf(
            '<?php require %s; \Straventa\LatihSnap\Response::reject("52", \Straventa\LatihSnap\Reason::BadSignature)->send();',
            var_export(__DIR__ . '/../vendor/autoload.php', true),
        ));
        $free = stream_socket_server('tcp://127.0.0.1:0');
        $address = stream_socket_get_name($free, false);
        fclose($free);
        $server = proc_open(
            [PHP_BINARY, '-S', $address, $script],
            [1 => ['file', '/dev/null', 'w'], 2 => ['file', '/dev/null', 'w']],
            $pipes,
        );
        try {
            $context = stream_context_create(['http' => ['ignore_errors' => true, 'timeout' => 5]]);
            for ($try = 0, $body = false; $body === false && $try < 100; $try++) {
                usleep(50000);
                $body = @file_get_contents("http://$address/", false, $context);
            }
            $headers = $http_response_header ?? [];
        } finally {
            proc_terminate($server);
            proc_close($server);
            unlink($script);
        }
        self::assertSame('{"responseCode":"4015200","responseMessage":"the signature does not match"}', $body);
        self::assertStringContainsString(' 401 ', $headers[0]);
        self::assertContains('Content-Type: application/json', $headers);
        self::assertNotEmpty(preg_grep('/\AX-TIMESTAMP: \d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\+07:00\z/i', $headers));
    }
}
