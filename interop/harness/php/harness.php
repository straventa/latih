<?php

// Verifies each callback of cases.tsv with the PHP library.
// Usage: php harness.php <folder> <folder of the library's src>

declare(strict_types=1);

use Straventa\LatihSnap\Refused;
use Straventa\LatihSnap\Verifier;

[, $dir, $src] = $argv;
spl_autoload_register(function (string $class) use ($src): void {
    require $src . '/' . str_replace(['Straventa\\LatihSnap\\', '\\'], ['', '/'], $class) . '.php';
});

$rsa = Verifier::rsa(trim(file_get_contents("$dir/provider_public.pem")));
$hmac = Verifier::hmac(trim(file_get_contents("$dir/client_secret")));
foreach (file("$dir/cases.tsv", FILE_IGNORE_NEW_LINES) as $line) {
    [$name, $mode, $path, $lines, $body] = explode("\t", $line);
    $headers = [];
    foreach (explode("\n", base64_decode($lines)) as $header) {
        [$key, $value] = explode(': ', $header, 2);
        $headers[$key] = $value;
    }
    $result = 'ok';
    try {
        ($mode === 'hmac' ? $hmac : $rsa)->verify('POST', $path, $headers, base64_decode($body));
    } catch (Refused) {
        $result = 'refused';
    }
    echo "$name\t$result\n";
}
