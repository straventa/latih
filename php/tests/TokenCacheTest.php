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
        }, $this->dir . '/token');
    }

    /** Moves the time to refresh into the past. */
    private function age(): void
    {
        $file = $this->dir . '/token';
        $stored = json_decode(file_get_contents($file), true);
        file_put_contents($file, json_encode(['refreshAt' => time() - 1] + $stored));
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
        foreach ([[], ['accessToken' => 't'], ['accessToken' => '', 'expiresIn' => 9], ['accessToken' => 't', 'expiresIn' => '0']] as $answer) {
            try {
                (new TokenCache(fn () => $answer, $this->dir . '/token'))->get();
                self::fail('accepted');
            } catch (\UnexpectedValueException) {
                self::assertFileDoesNotExist($this->dir . '/token');
            }
        }
    }

    public function testAFailedFetchReleasesTheLock(): void
    {
        try {
            (new TokenCache(fn () => throw new \RuntimeException('down'), $this->dir . '/token'))->get();
            self::fail('no error');
        } catch (\RuntimeException) {
        }
        $calls = 0;
        self::assertSame('token-1', $this->cache(900, $calls)->get());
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
