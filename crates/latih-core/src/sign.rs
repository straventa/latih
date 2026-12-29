use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine,
};
use hmac::{Hmac, KeyInit, Mac};
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, PrivateKeyInfoRef, SubjectPublicKeyInfoRef};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::traits::PublicKeyParts;
use rsa::{PrivateKey, PublicKey};
use sha2::{Sha256, Sha512};
use std::fmt;

/// The key or secret cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyError {
    /// Expected `BEGIN PRIVATE KEY` (PKCS#8, RSA).
    Private,
    /// Expected `BEGIN PUBLIC KEY` (SPKI, RSA).
    Public,
    /// The RSA key is shorter than 2048 bits.
    TooShort,
    /// The client secret is blank, so anyone could sign with it.
    BlankSecret,
    /// The client secret is a PEM key, or the base64 inside one. A provider's
    /// public key is known to everyone, so using it as the secret would let
    /// anyone sign.
    SecretIsPem,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KeyError::Private => "not an RSA private key in PKCS#8 PEM (BEGIN PRIVATE KEY)",
            KeyError::Public => "not an RSA public key in PEM (BEGIN PUBLIC KEY)",
            KeyError::TooShort => "the RSA key is shorter than 2048 bits",
            KeyError::BlankSecret => "the client secret is blank",
            KeyError::SecretIsPem => "the client secret is a PEM key, not a shared secret",
        })
    }
}

impl std::error::Error for KeyError {}

/// SHA256withRSA, in base64. For test keys only, unless the `getrandom` feature
/// is on: without it, signing is not blinded against timing attacks. Refuses a
/// key shorter than 2048 bits.
pub fn sign_rsa(private_key_pem: &str, string_to_sign: &str) -> Result<String, KeyError> {
    let key = PrivateKey::from_pkcs8_pem(private_key_pem).map_err(|_| KeyError::Private)?;
    if key.n().bit_width() < 2048 {
        return Err(KeyError::TooShort);
    }
    let signature = SigningKey::<Sha256>::new(key)
        .try_sign(string_to_sign.as_bytes())
        .map_err(|_| KeyError::Private)?;
    Ok(STANDARD.encode(signature.to_bytes()))
}

/// Whether `signature` (base64) is right. An error means the key is unusable.
pub fn verify_rsa(
    public_key_pem: &str,
    string_to_sign: &str,
    signature: &str,
) -> Result<bool, KeyError> {
    let key = ParsedKey::rsa(public_key_pem)?;
    Ok(STANDARD
        .decode(signature)
        .is_ok_and(|bytes| key.matches(string_to_sign, &bytes)))
}

/// HMAC-SHA512, in base64.
pub fn sign_hmac(client_secret: &str, string_to_sign: &str) -> Result<String, KeyError> {
    let mac = mac(client_secret, string_to_sign)?;
    Ok(STANDARD.encode(mac.finalize().into_bytes()))
}

/// Whether `signature` (base64) is right. Compares in constant time. An error
/// means the secret is unusable.
pub fn verify_hmac(
    client_secret: &str,
    string_to_sign: &str,
    signature: &str,
) -> Result<bool, KeyError> {
    let key = ParsedKey::hmac(client_secret)?;
    Ok(STANDARD
        .decode(signature)
        .is_ok_and(|bytes| key.matches(string_to_sign, &bytes)))
}

/// A key or secret that passed the safety checks.
pub(crate) enum ParsedKey {
    Rsa(VerifyingKey<Sha256>),
    Hmac(String),
}

impl ParsedKey {
    pub(crate) fn rsa(public_key_pem: &str) -> Result<Self, KeyError> {
        let key = PublicKey::from_public_key_pem(public_key_pem).map_err(|_| KeyError::Public)?;
        if key.n().bit_width() < 2048 {
            return Err(KeyError::TooShort);
        }
        Ok(ParsedKey::Rsa(VerifyingKey::new(key)))
    }

    pub(crate) fn hmac(client_secret: &str) -> Result<Self, KeyError> {
        check_secret(client_secret)?;
        Ok(ParsedKey::Hmac(client_secret.to_owned()))
    }

    /// Whether the decoded `signature` is right for `string_to_sign`.
    pub(crate) fn matches(&self, string_to_sign: &str, signature: &[u8]) -> bool {
        match self {
            ParsedKey::Rsa(key) => Signature::try_from(signature)
                .is_ok_and(|s| key.verify(string_to_sign.as_bytes(), &s).is_ok()),
            ParsedKey::Hmac(secret) => hmac_of(secret, string_to_sign)
                .verify_slice(signature)
                .is_ok(),
        }
    }
}

fn check_secret(client_secret: &str) -> Result<(), KeyError> {
    let secret = client_secret.trim();
    if secret.chars().all(is_noise) {
        return Err(KeyError::BlankSecret);
    }
    if secret.contains("-----BEGIN") || is_bare_key(secret) {
        return Err(KeyError::SecretIsPem);
    }
    Ok(())
}

/// What a settings file may add around a value.
fn is_noise(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '\u{feff}')
}

/// Whether the text is a key pasted without its PEM lines, with or without
/// quotes, line breaks, a byte order mark or the `=` at its end.
fn is_bare_key(text: &str) -> bool {
    let base64: String = text.chars().filter(|c| !is_noise(*c)).collect();
    let decoded = STANDARD_NO_PAD.decode(base64.trim_end_matches('='));
    decoded.is_ok_and(|der| {
        SubjectPublicKeyInfoRef::try_from(der.as_slice()).is_ok()
            || PrivateKeyInfoRef::try_from(der.as_slice()).is_ok()
            || is_other_key(&der)
    })
}

/// Whether the DER is a PKCS#1 public or private key, or a certificate, going
/// by the types of its parts.
fn is_other_key(der: &[u8]) -> bool {
    const INTEGER: u8 = 0x02;
    const BIT_STRING: u8 = 0x03;
    const SEQUENCE: u8 = 0x30;
    let Some((SEQUENCE, mut parts, [])) = der_value(der) else {
        return false;
    };
    let mut tags = Vec::new();
    while !parts.is_empty() {
        let Some((tag, _, rest)) = der_value(parts) else {
            return false;
        };
        tags.push(tag);
        parts = rest;
    }
    match tags[..] {
        [INTEGER, INTEGER] | [SEQUENCE, SEQUENCE, BIT_STRING] => true,
        // RSAPrivateKey: a version and eight numbers, or more.
        _ => tags.len() >= 9 && tags.iter().take(9).all(|tag| *tag == INTEGER),
    }
}

/// The tag and content of the first DER value, and what follows it.
fn der_value(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&[tag, first], rest) = der.split_first_chunk()?;
    let (length, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        0x81..=0x84 => {
            let (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            let length = bytes.iter().fold(0, |n, b| (n << 8) | usize::from(*b));
            (length, rest)
        }
        _ => return None,
    };
    let (content, rest) = rest.split_at_checked(length)?;
    Some((tag, content, rest))
}

fn mac(client_secret: &str, string_to_sign: &str) -> Result<Hmac<Sha512>, KeyError> {
    check_secret(client_secret)?;
    Ok(hmac_of(client_secret, string_to_sign))
}

fn hmac_of(client_secret: &str, string_to_sign: &str) -> Hmac<Sha512> {
    let mut mac = Hmac::<Sha512>::new_from_slice(client_secret.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(string_to_sign.as_bytes());
    mac
}
