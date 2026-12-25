<?php

declare(strict_types=1);

namespace Straventa\LatihSnap;

/**
 * Keeps one access token for every PHP process that names the same file. It is
 * replaced 60 seconds before it ends, or half way through a life shorter than
 * two minutes. A lock makes callers wait for one request and share its result.
 * If an early renewal fails, the old token is given while it lasts.
 *
 * The file holds the token: give it a folder that only your app can read.
 */
final class TokenCache
{
    private const EARLY_SECONDS = 60;

    /**
     * @param \Closure(): array<array-key, mixed> $fetch asks for a token and
     *     gives the decoded answer, with accessToken and expiresIn
     */
    public function __construct(private readonly \Closure $fetch, private readonly string $file)
    {
    }

    public function get(): string
    {
        return $this->fresh() ?? $this->locked(function (): string {
            // Another caller may have fetched one while we waited.
            return $this->fresh() ?? $this->renew();
        });
    }

    /** Drops a token the provider no longer accepts, unless it was replaced already. */
    public function forget(#[\SensitiveParameter] string $token): void
    {
        $this->locked(function () use ($token): void {
            if (($this->stored()['token'] ?? null) === $token) {
                unlink($this->file);
            }
        });
    }

    private function fresh(): ?string
    {
        $stored = $this->stored();

        return $stored !== null && time() < $stored['refreshAt'] ? $stored['token'] : null;
    }

    private function renew(): string
    {
        try {
            return $this->refresh();
        } catch (\Throwable $e) {
            $stored = $this->stored();
            if ($stored !== null && time() < $stored['expiresAt']) {
                return $stored['token'];
            }
            throw $e;
        }
    }

    /** @return ?array{token: string, refreshAt: int, expiresAt: int} */
    private function stored(): ?array
    {
        clearstatcache(true, $this->file);
        $stored = is_file($this->file) ? json_decode((string) @file_get_contents($this->file), true) : null;

        return is_string($stored['token'] ?? null)
            && is_int($stored['refreshAt'] ?? null)
            && is_int($stored['expiresAt'] ?? null) ? $stored : null;
    }

    private function refresh(): string
    {
        $sent = time();
        $answer = ($this->fetch)();
        $token = $answer['accessToken'] ?? null;
        $life = filter_var($answer['expiresIn'] ?? null, FILTER_VALIDATE_INT, ['options' => ['min_range' => 1]]);
        if (!is_string($token) || trim($token) === '' || $life === false) {
            throw new \UnexpectedValueException('the token answer has no accessToken or expiresIn');
        }
        $refreshAt = $sent + $life - min(self::EARLY_SECONDS, intdiv($life, 2));

        // Written beside the file and renamed, so no reader sees half of it.
        // tempnam makes a file that only its owner can read.
        $part = tempnam(dirname($this->file), 'token');
        if (
            $part === false
            || file_put_contents($part, json_encode(['token' => $token, 'refreshAt' => $refreshAt, 'expiresAt' => $sent + $life])) === false
            || !rename($part, $this->file)
        ) {
            throw new \RuntimeException('cannot write the token file');
        }

        return $token;
    }

    /**
     * @template T
     * @param \Closure(): T $work
     * @return T
     */
    private function locked(\Closure $work): mixed
    {
        $lock = fopen($this->file . '.lock', 'c');
        if ($lock === false || !flock($lock, LOCK_EX)) {
            throw new \RuntimeException('cannot lock the token file');
        }
        try {
            return $work();
        } finally {
            fclose($lock);
        }
    }
}
