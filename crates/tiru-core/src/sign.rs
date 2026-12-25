use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, KeyInit, Mac};
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::traits::PublicKeyParts;
use rsa::{PrivateKey, PublicKey};
use sha2::{Sha256, Sha512};
use std::fmt;

/// The key or secret cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Expected `BEGIN PRIVATE KEY` (PKCS#8, RSA).
    Private,
    /// Expected `BEGIN PUBLIC KEY` (SPKI, RSA).
    Public,
    /// The RSA key is shorter than 2048 bits.
    TooShort,
    /// The client secret is blank, so anyone could sign with it.
    BlankSecret,
    /// The client secret is a PEM key. A provider's public key is known to
    /// everyone, so using it as the secret would let anyone sign.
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

/// SHA256withRSA, in base64. For test keys only: signing is not blinded
/// against timing attacks.
pub fn sign_rsa(private_key_pem: &str, string_to_sign: &str) -> Result<String, KeyError> {
    let key = PrivateKey::from_pkcs8_pem(private_key_pem).map_err(|_| KeyError::Private)?;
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
    let key = PublicKey::from_public_key_pem(public_key_pem).map_err(|_| KeyError::Public)?;
    if key.n().bit_width() < 2048 {
        return Err(KeyError::TooShort);
    }
    let Some(signature) = STANDARD
        .decode(signature)
        .ok()
        .and_then(|bytes| Signature::try_from(bytes.as_slice()).ok())
    else {
        return Ok(false);
    };
    Ok(VerifyingKey::<Sha256>::new(key)
        .verify(string_to_sign.as_bytes(), &signature)
        .is_ok())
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
    let mac = mac(client_secret, string_to_sign)?;
    Ok(STANDARD
        .decode(signature)
        .is_ok_and(|bytes| mac.verify_slice(&bytes).is_ok()))
}

fn mac(client_secret: &str, string_to_sign: &str) -> Result<Hmac<Sha512>, KeyError> {
    let secret = client_secret.trim();
    if secret.is_empty() {
        return Err(KeyError::BlankSecret);
    }
    if secret.starts_with("-----BEGIN") {
        return Err(KeyError::SecretIsPem);
    }
    let mut mac = Hmac::<Sha512>::new_from_slice(client_secret.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(string_to_sign.as_bytes());
    Ok(mac)
}
