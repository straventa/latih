package io.github.straventa.latih;

import io.github.straventa.latih.BadKeyException.Problem;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.MessageDigest;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.SignatureException;
import java.security.interfaces.RSAPublicKey;
import java.security.spec.PKCS8EncodedKeySpec;
import java.security.spec.X509EncodedKeySpec;
import java.util.Base64;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;

/** RSA and HMAC with the platform's own crypto, and the checks on keys. */
final class Signatures {
    private Signatures() {}

    /** A key or secret that passed the checks and can test a signature. */
    interface Check {
        boolean matches(String stringToSign, byte[] signature);
    }

    static Check rsaPublic(String pem) {
        RSAPublicKey key;
        try {
            byte[] der = pemBytes(pem, "PUBLIC KEY", Problem.PUBLIC);
            key = (RSAPublicKey)
                    KeyFactory.getInstance("RSA").generatePublic(new X509EncodedKeySpec(der));
        } catch (GeneralSecurityException e) {
            throw new BadKeyException(Problem.PUBLIC);
        }
        if (key.getModulus().bitLength() < 2048) {
            throw new BadKeyException(Problem.TOO_SHORT);
        }
        return (stringToSign, signature) -> {
            try {
                Signature verifier = Signature.getInstance("SHA256withRSA");
                verifier.initVerify(key);
                verifier.update(stringToSign.getBytes(StandardCharsets.UTF_8));
                return verifier.verify(signature);
            } catch (SignatureException e) {
                return false;
            } catch (GeneralSecurityException e) {
                throw new IllegalStateException("SHA256withRSA is not available", e);
            }
        };
    }

    static Check hmac(String clientSecret) {
        checkSecret(clientSecret);
        return (stringToSign, signature) ->
                MessageDigest.isEqual(hmacSha512(clientSecret, stringToSign), signature);
    }

    /** SHA256withRSA in base64. The platform blinds the private key operation. */
    static String signRsa(String privateKeyPem, String stringToSign) {
        try {
            byte[] der = pemBytes(privateKeyPem, "PRIVATE KEY", Problem.PRIVATE);
            PrivateKey key =
                    KeyFactory.getInstance("RSA").generatePrivate(new PKCS8EncodedKeySpec(der));
            if (((java.security.interfaces.RSAKey) key).getModulus().bitLength() < 2048) {
                throw new BadKeyException(Problem.TOO_SHORT);
            }
            Signature signer = Signature.getInstance("SHA256withRSA");
            signer.initSign(key);
            signer.update(stringToSign.getBytes(StandardCharsets.UTF_8));
            return Base64.getEncoder().encodeToString(signer.sign());
        } catch (GeneralSecurityException e) {
            throw new BadKeyException(Problem.PRIVATE);
        }
    }

    /** HMAC-SHA512 in base64. */
    static String signHmac(String clientSecret, String stringToSign) {
        checkSecret(clientSecret);
        return Base64.getEncoder().encodeToString(hmacSha512(clientSecret, stringToSign));
    }

    /** The bytes of padded, canonical base64, or null for anything else. */
    static byte[] base64(String text) {
        try {
            byte[] bytes = Base64.getDecoder().decode(text);
            return Base64.getEncoder().encodeToString(bytes).equals(text) ? bytes : null;
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    private static byte[] hmacSha512(String secret, String text) {
        try {
            Mac mac = Mac.getInstance("HmacSHA512");
            mac.init(new SecretKeySpec(secret.getBytes(StandardCharsets.UTF_8), "HmacSHA512"));
            return mac.doFinal(text.getBytes(StandardCharsets.UTF_8));
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException("HmacSHA512 is not available", e);
        }
    }

    private static byte[] pemBytes(String pem, String label, Problem problem) {
        String text = pem.strip();
        String begin = "-----BEGIN " + label + "-----";
        String end = "-----END " + label + "-----";
        if (!text.startsWith(begin) || !text.endsWith(end)) {
            throw new BadKeyException(problem);
        }
        try {
            String body = text.substring(begin.length(), text.length() - end.length());
            return Base64.getMimeDecoder().decode(body);
        } catch (IllegalArgumentException e) {
            throw new BadKeyException(problem);
        }
    }

    private static void checkSecret(String clientSecret) {
        // What is left of a pasted value without white space, quotes and a byte order mark.
        StringBuilder kept = new StringBuilder();
        clientSecret
                .codePoints()
                .filter(c -> !isSpace(c) && c != '"' && c != '\'' && c != 0xfeff)
                .forEach(kept::appendCodePoint);
        if (kept.length() == 0) {
            throw new BadKeyException(Problem.BLANK_SECRET);
        }
        if (clientSecret.contains("-----BEGIN") || isBareKey(kept.toString())) {
            throw new BadKeyException(Problem.SECRET_IS_PEM);
        }
    }

    private static boolean isSpace(int c) {
        return Character.isWhitespace(c) || Character.isSpaceChar(c) || c == 0x85;
    }

    /** Whether the text is a key pasted without its PEM lines, with or without its padding. */
    private static boolean isBareKey(String text) {
        int end = text.length();
        while (end > 0 && text.charAt(end - 1) == '=') {
            end--;
        }
        try {
            return isKeyStructure(Base64.getDecoder().decode(text.substring(0, end)));
        } catch (IllegalArgumentException e) {
            return false;
        }
    }

    /**
     * A public key (SPKI) is SEQUENCE { SEQUENCE, BIT STRING }. A private key (PKCS#8) is
     * SEQUENCE { INTEGER, SEQUENCE, OCTET STRING, ... }. The older RSA forms (PKCS#1) begin
     * SEQUENCE { INTEGER, INTEGER }, and a certificate is SEQUENCE { SEQUENCE, SEQUENCE, BIT
     * STRING }.
     */
    private static boolean isKeyStructure(byte[] der) {
        int[] outer = element(der, 0, der.length);
        if (outer == null || outer[0] != 0x30 || outer[2] != der.length) {
            return false;
        }
        StringBuilder tags = new StringBuilder();
        for (int at = outer[1]; at < der.length; ) {
            int[] inner = element(der, at, der.length);
            if (inner == null) {
                return false;
            }
            tags.append(String.format("%02x.", inner[0]));
            at = inner[2];
        }
        String found = tags.toString();
        return found.equals("30.03.")
                || found.equals("30.30.03.")
                || found.startsWith("02.30.04.")
                || found.startsWith("02.02.");
    }

    /** The tag, start and end of the DER element at {@code at}, or null. */
    private static int[] element(byte[] der, int at, int limit) {
        if (limit - at < 2) {
            return null;
        }
        int tag = der[at] & 0xff;
        long length = der[at + 1] & 0xff;
        int start = at + 2;
        if (length > 127) {
            int count = (int) length - 128;
            if (count < 1 || count > 4 || limit - start < count) {
                return null;
            }
            length = 0;
            for (int i = 0; i < count; i++) {
                length = length << 8 | (der[start++] & 0xff);
            }
        }
        return length > limit - start ? null : new int[] {tag, start, start + (int) length};
    }
}
