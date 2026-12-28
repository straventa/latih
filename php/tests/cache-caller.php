<?php

// One caller of the token cache, run many times at once by TokenCacheTest.

declare(strict_types=1);

require __DIR__ . '/../vendor/autoload.php';

[, $dir, $start] = $argv;
set_time_limit(20);
time_sleep_until((float) $start);

echo (new Straventa\LatihSnap\TokenCache(function () use ($dir): array {
    file_put_contents("$dir/calls", "fetch\n", FILE_APPEND);
    usleep(300000);

    return ['accessToken' => 'shared-token', 'expiresIn' => '900'];
}, "$dir/token", 'client'))->get();
