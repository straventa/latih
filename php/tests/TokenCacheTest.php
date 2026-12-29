<?php

declare(strict_types=1);

namespace Straventa\LatihSnap\Tests;

use PHPUnit\Framework\TestCase;
use Straventa\LatihSnap\TokenCache;

final class TokenCacheTest extends TestCase
{
    private string $dir;

    protected function setUp(): void
    {
        $this->dir = sys_get_temp_dir() . '/latih-cache-' . bin2hex(random_bytes(6));
        mkdir($this->dir, 0700);
    }

    protected function tearDown(): void
    {
        array_map(unlink(...), glob($this->dir . '/*'));
        rmdir($this->dir);
    }

    private function cache(string|int $expiresIn, int &$calls): TokenCache
    {
        return new TokenCache(function () use ($expiresIn, &$calls): array {
            $calls++;

            return ['accessToken' => "token-$calls", 'expiresIn' => $expiresIn];
        }, $this->dir . '/token', 'client');
    }

    /** Moves a stored time into the past. */
    private function age(string $time = 'refreshAt'): void
    {
        $file = $this->dir . '/token';
        $stored = json_decode(file_get_contents($file), true);
        file_put_contents($file, json_encode([$time => time() - 1] + $stored));
    }

    public function testOneTokenIsKeptAndShared(): void
    {
        $calls = 0;
        $cache = $this->cache('900', $calls);
        self::assertSame('token-1', $cache->get());
        self::assertSame('token-1', $cache->get());
        self::assertSame('token-1', $this->cache('900', $calls)->get());
        self::assertSame(1, $calls);
        self::assertSame(0600, fileperms($this->dir . '/token') & 0777);
    }

    public function testItRefreshesEarly(): void
    {
        $calls = 0;
        $cache = $this->cache(900, $calls);
        $before = time();
        $cache->get();
        $refreshAt = json_decode(file_get_contents($this->dir . '/token'), true)['refreshAt'];
        self::assertEqualsWithDelta($before + 840, $refreshAt, 2);
        $this->age();
        self::assertSame('token-2', $cache->get());
    }

    public function testAShortLifeIsRenewedHalfWay(): void
    {
        $calls = 0;
        $before = time();
        $this->cache(20, $calls)->get();
        $stored = json_decode(file_get_contents($this->dir . '/token'), true);
        self::assertEqualsWithDelta($before + 10, $stored['refreshAt'], 2);
        self::assertSame($stored['refreshAt'] + 10, $stored['expiresAt']);
    }

    public function testADamagedTokenFileIsFetchedAgain(): void
    {
        $calls = 0;
        $this->cache(900, $calls)->get();
        $good = file_get_contents($this->dir . '/token');
        $asText = static fn (string $key): string => json_encode([$key => '9999999999'] + json_decode($good, true));
        $damaged = ['', 'null', '5', '"text"', '[]', substr($good, 0, -1), $asText('refreshAt'), $asText('expiresAt')];
        foreach ($damaged as $i => $content) {
            file_put_contents($this->dir . '/token', $content);
            self::assertSame('token-' . ($i + 2), $this->cache(900, $calls)->get(), $content);
        }
    }

    public function testForgetDropsOnlyTheTokenNamed(): void
    {
        $calls = 0;
        $cache = $this->cache(900, $calls);
        $cache->get();
        $cache->forget('an-older-token');
        self::assertSame('token-1', $cache->get());
        $cache->forget('token-1');
        self::assertSame('token-2', $cache->get());
    }

    public function testAnAnswerWithoutATokenIsNotKept(): void
    {
        foreach ([[], ['accessToken' => 't'], ['accessToken' => '', 'expiresIn' => 9], ['accessToken' => '  ', 'expiresIn' => 9], ['accessToken' => 't', 'expiresIn' => '0'], ['accessToken' => 't', 'expiresIn' => -1], ['accessToken' => 't', 'expiresIn' => '9.5'], ['accessToken' => 't', 'expiresIn' => 'soon'], ['accessToken' => 7, 'expiresIn' => 9]] as $answer) {
            try {
                (new TokenCache(fn () => $answer, $this->dir . '/token', 'client'))->get();
                self::fail('accepted');
            } catch (\UnexpectedValueException) {
                self::assertFileDoesNotExist($this->dir . '/token');
            }
        }
    }

    public function testAFailedFetchReleasesTheLock(): void
    {
        try {
            (new TokenCache(fn () => throw new \RuntimeException('down'), $this->dir . '/token', 'client'))->get();
            self::fail('no error');
        } catch (\RuntimeException) {
        }
        $calls = 0;
        self::assertSame('token-1', $this->cache(900, $calls)->get());
    }

    public function testAFailedRenewalLeavesTheOldTokenUntilItEnds(): void
    {
        $calls = 0;
        $this->cache(900, $calls)->get();
        $down = new TokenCache(fn () => throw new \RuntimeException('down'), $this->dir . '/token', 'client');
        $this->age();
        self::assertSame('token-1', $down->get());
        $this->age('expiresAt');
        $this->expectExceptionMessage('down');
        $down->get();
    }

    public function testATokenIsOnlyGivenToItsOwnIdentity(): void
    {
        $calls = 0;
        $this->cache(900, $calls)->get();
        $other = new TokenCache(fn () => ['accessToken' => 'other', 'expiresIn' => 900], $this->dir . '/token', 'client-2');
        self::assertSame('other', $other->get());
        self::assertSame('token-2', $this->cache(900, $calls)->get());
        self::assertStringNotContainsString('client', file_get_contents($this->dir . '/token'));
    }

    public function testABlankIdentityIsRefused(): void
    {
        $this->expectException(\InvalidArgumentException::class);
        new TokenCache(fn () => [], $this->dir . '/token', ' ');
    }

    public function testNobodyWaitsForARenewalWhileTheTokenLasts(): void
    {
        $calls = 0;
        $cache = $this->cache(900, $calls);
        $cache->get();
        $this->age();
        // Another process holds the lock, as one does while it asks the provider.
        $holder = proc_open(
            [PHP_BINARY, '-r', '$f = fopen($argv[1], "c"); flock($f, LOCK_EX); echo "locked"; sleep(3);', $this->dir . '/token.lock'],
            [1 => ['pipe', 'w']],
            $pipes,
        );
        self::assertSame('locked', fread($pipes[1], 6));
        $token = $cache->get();
        proc_terminate($holder);
        proc_close($holder);
        self::assertSame('token-1', $token);
        self::assertSame(1, $calls);
    }

    public function testAFailedRenewalIsNotTriedAgainAtOnce(): void
    {
        $calls = 0;
        $this->cache(900, $calls)->get();
        $this->age();
        $tries = 0;
        $down = new TokenCache(function () use (&$tries): array {
            $tries++;
            throw new \RuntimeException('down');
        }, $this->dir . '/token', 'client');
        self::assertSame('token-1', $down->get());
        self::assertSame('token-1', $down->get());
        self::assertSame(1, $tries);
        $refreshAt = json_decode(file_get_contents($this->dir . '/token'), true)['refreshAt'];
        self::assertEqualsWithDelta(time() + 5, $refreshAt, 2);
    }

    public function testATemporaryFileIsNotLeftWhenTheRenameFails(): void
    {
        // A folder in the place of the token file makes the rename fail.
        mkdir($this->dir . '/token');
        $calls = 0;
        try {
            $this->cache(900, $calls)->get();
            self::fail('written');
        } catch (\RuntimeException $e) {
            self::assertSame('cannot write the token file', $e->getMessage());
        } finally {
            rmdir($this->dir . '/token');
        }
        self::assertSame([$this->dir . '/token.lock'], glob($this->dir . '/*'));
    }

    public function testATokenIsNotWrittenToTheSystemTemporaryFolder(): void
    {
        touch($this->dir . '/token.lock');
        chmod($this->dir, 0500);
        if (is_writable($this->dir)) {
            self::markTestSkipped('this user can write to any folder');
        }
        $before = glob(sys_get_temp_dir() . '/token*');
        $calls = 0;
        try {
            $this->cache(900, $calls)->get();
            self::fail('written');
        } catch (\RuntimeException $e) {
            self::assertSame('cannot write the token file', $e->getMessage());
        } finally {
            chmod($this->dir, 0700);
        }
        self::assertSame($before, glob(sys_get_temp_dir() . '/token*'));
    }

    public function testManyProcessesMakeOneRequest(): void
    {
        $start = microtime(true) + 1.0;
        $running = [];
        for ($i = 0; $i < 20; $i++) {
            $process = proc_open(
                [PHP_BINARY, __DIR__ . '/cache-caller.php', $this->dir, (string) $start],
                [1 => ['pipe', 'w'], 2 => ['pipe', 'w']],
                $pipes,
            );
            $running[] = [$process, $pipes];
        }
        foreach ($running as [$process, $pipes]) {
            $token = stream_get_contents($pipes[1]);
            $errors = stream_get_contents($pipes[2]);
            self::assertSame(0, proc_close($process), $errors);
            self::assertSame('shared-token', $token, $errors);
        }
        self::assertSame("fetch\n", file_get_contents($this->dir . '/calls'));
    }
}
