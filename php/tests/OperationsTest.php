<?php

declare(strict_types=1);

namespace Straventa\LatihSnap\Tests;

use PHPUnit\Framework\TestCase;
use Straventa\LatihSnap\Reason;
use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Response;
use Straventa\LatihSnap\Signer;
use Straventa\LatihSnap\Snap;
use Straventa\LatihSnap\TestCallback;
use Straventa\LatihSnap\TokenVerifier;
use Straventa\LatihSnap\Verifier;

final class OperationsTest extends TestCase
{
    private static function key(string $file): string
    {
        return file_get_contents(__DIR__ . "/../../spec/keys/$file");
    }

    public function testASignedTestCallbackVerifies(): void
    {
        $body = '{"originalReferenceNo":"REF-1"}';
        $rsa = TestCallback::signed('/v1.0/qr/qr-mpm-notify', $body, self::key('rsa-private.pem'));
        $verified = Verifier::rsa(self::key('rsa-public.pem'))
            ->verify($rsa->method, $rsa->path, $rsa->headers, $rsa->body);
        self::assertSame($body, $verified->body);

        $secret = self::key('hmac-secret.txt');
        $hmac = TestCallback::signed('/v1.0/debit/notify', $body, $secret, 'a-token');
        self::assertSame('Bearer a-token', $hmac->headers['Authorization']);
        self::assertSame($body, Verifier::hmac($secret)->verify('POST', $hmac->path, $hmac->headers, $body)->body);
    }

    public function testASignedTokenRequestVerifiesNow(): void
    {
        $headers = Signer::signTokenRequest('client-1', self::key('rsa-private.pem'));
        $slot = (new TokenVerifier('client-1', self::key('rsa-public.pem')))->verifyTokenRequest($headers);
        self::assertSame('Current', $slot->name);
    }

    public function testTheTimestampIsInJakarta(): void
    {
        self::assertSame('1970-01-01T07:00:00+07:00', Snap::timestamp(0));
        self::assertSame(1768446000, Snap::unixSeconds('2026-01-15T10:00:00+07:00'));
    }

    public function testAck(): void
    {
        $response = Response::ack('52');
        self::assertSame(200, $response->status);
        self::assertSame('{"responseCode":"2005200","responseMessage":"Successful"}', $response->body);
        self::assertSame('application/json', $response->headers['Content-Type']);
        self::assertNotNull(Snap::unixSeconds($response->headers['X-TIMESTAMP']));

        $va = Response::ack('25', ['virtualAccountData' => ['trxId' => 'a/b']]);
        self::assertStringContainsString('"virtualAccountData":{"trxId":"a/b"}', $va->body);
    }

    public function testFieldsNeverReplaceTheResponseCodeOrMessage(): void
    {
        $response = Response::ack('25', ['responseCode' => '5002500', 'responseMessage' => 'no']);
        self::assertSame('{"responseCode":"2002500","responseMessage":"Successful"}', $response->body);
    }

    public function testACallbackTimeNotInTheSnapFormIsRefusedAtAnyAge(): void
    {
        $secret = self::key('hmac-secret.txt');
        $got = static function (string $time) use ($secret): string {
            $headers = Signer::signTransaction('POST', '/n', '{}', $secret, 'a-token', $time);
            try {
                Verifier::hmac($secret)->verify('POST', '/n', $headers, '{}');
            } catch (Refused $e) {
                return $e->reason->name;
            }

            return 'Ok';
        };
        foreach (['yesterday', '2026-01-15 10:00:00+07:00', '2026-02-30T10:00:00Z'] as $time) {
            self::assertSame('MalformedTimestamp', $got($time), $time);
        }
        self::assertSame('Ok', $got('2001-01-01T00:00:00.5Z'));
    }

    public function testTheSignedAccessTokenIsReturnedAndHidden(): void
    {
        $secret = self::key('hmac-secret.txt');
        $test = TestCallback::signed('/n', '{}', $secret, 'secret-token');
        // Two spaces: the token is the one the signature covers.
        $headers = ['Authorization' => 'Bearer  secret-token'] + $test->headers;
        $verified = Verifier::hmac($secret)->verify('POST', '/n', $headers, '{}');
        self::assertSame('secret-token', $verified->accessToken);
        self::assertStringNotContainsString('secret-token', print_r($verified, true));
        ob_start();
        var_dump($verified);
        self::assertStringNotContainsString('secret-token', ob_get_clean());

        $rsa = TestCallback::signed('/n', '{}', self::key('rsa-private.pem'));
        $verifier = Verifier::rsa(self::key('rsa-public.pem'));
        self::assertNull($verifier->verify('POST', '/n', $rsa->headers, '{}')->accessToken);
    }

    public function testABlankClientIdIsRefused(): void
    {
        $this->expectException(\InvalidArgumentException::class);
        new TokenVerifier(' ', self::key('rsa-public.pem'));
    }

    public function testEveryReasonHasItsStatusAndCode(): void
    {
        $expected = [
            'MissingSignature' => '4005202',
            'MissingTimestamp' => '4005202',
            'MissingToken' => '4015201',
            'WrongClientId' => '4015200',
            'MalformedTimestamp' => '4005201',
            'StaleTimestamp' => '4015200',
            'MalformedBody' => '4005200',
            'RepeatedHeader' => '4005201',
            'BadSignature' => '4015200',
            'InvalidToken' => '4015201',
            'BadRequest' => '4005200',
            'TransactionNotFound' => '4045201',
            'InvalidAmount' => '4045213',
            'InternalError' => '5005200',
        ];
        foreach (Reason::cases() as $reason) {
            $response = Response::reject('52', $reason);
            $code = json_decode($response->body, true)['responseCode'];
            self::assertSame($expected[$reason->name], $code, $reason->name);
            self::assertSame((int) substr($code, 0, 3), $response->status, $reason->name);
        }
        self::assertSame('4012400', json_decode(Response::reject('24', Reason::BadSignature)->body, true)['responseCode']);
    }

    public function testTheServiceCodeIsTwoDigits(): void
    {
        $this->expectException(\InvalidArgumentException::class);
        Response::ack('520');
    }
}
