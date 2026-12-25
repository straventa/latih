<?php

declare(strict_types=1);

namespace Straventa\LatihSnap;

/**
 * Loads keys and secrets and refuses the unsafe ones.
 *
 * @internal
 */
final class Key
{
    public static function publicKey(#[\SensitiveParameter] string $pem): \OpenSSLAsymmetricKey
    {
        // The first line is checked because OpenSSL also takes certificates
        // and file:// paths.
        $key = str_starts_with(ltrim($pem), '-----BEGIN PUBLIC KEY-----')
            ? openssl_pkey_get_public($pem)
            : false;

        return self::rsa($key, KeyProblem::PublicKey);
    }

    public static function privateKey(#[\SensitiveParameter] string $pem): \OpenSSLAsymmetricKey
    {
        $key = str_starts_with(ltrim($pem), '-----BEGIN PRIVATE KEY-----')
            ? openssl_pkey_get_private($pem)
            : false;

        return self::rsa($key, KeyProblem::PrivateKey);
    }

    public static function secret(#[\SensitiveParameter] string $secret): string
    {
        // White space, quotes and a byte order mark.
        $bare = str_replace(
            [' ', "\t", "\r", "\n", "\f", "\v", '"', "'", "\u{a0}", "\u{feff}"],
            '',
            $secret,
        );
        if ($bare === '') {
            throw new KeyError(KeyProblem::BlankSecret);
        }
        if (str_contains($secret, '-----BEGIN') || self::isBareKey($bare)) {
            throw new KeyError(KeyProblem::SecretIsPem);
        }

        return $secret;
    }

    /** Whether the text is a key pasted without its PEM lines. */
    private static function isBareKey(#[\SensitiveParameter] string $base64): bool
    {
        $der = base64_decode($base64, true);
        // A key in DER is a sequence, which starts with 0x30.
        if ($der === false || !str_starts_with($der, "\x30")) {
            return false;
        }
        $lines = chunk_split(base64_encode($der), 64, "\n");
        foreach (['PUBLIC' => openssl_pkey_get_public(...), 'PRIVATE' => openssl_pkey_get_private(...)] as $kind => $load) {
            if ($load("-----BEGIN $kind KEY-----\n$lines-----END $kind KEY-----\n") !== false) {
                return true;
            }
        }

        return false;
    }

    private static function rsa(\OpenSSLAsymmetricKey|false $key, KeyProblem $problem): \OpenSSLAsymmetricKey
    {
        $details = $key === false ? false : openssl_pkey_get_details($key);
        if ($details === false || $details['type'] !== OPENSSL_KEYTYPE_RSA) {
            throw new KeyError($problem);
        }
        if ($details['bits'] < 2048) {
            throw new KeyError(KeyProblem::TooShort);
        }

        return $key;
    }
}
