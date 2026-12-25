use latih_core::{sign_rsa, KeyError, Verifier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// How requests are signed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signing {
    /// SHA256withRSA, without an access token.
    Rsa,
    /// HMAC-SHA512 with the client secret, over an access token.
    #[default]
    Hmac,
}

/// Upper bounds. Lists drop their oldest entry when full.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Bytes of a request body, and of an answer from the app that is read.
    pub max_body: usize,
    /// Payments of each product.
    pub max_payments: usize,
    /// Entries in the request log, and in the callback log.
    pub max_log: usize,
    /// Callbacks waiting to be sent.
    pub max_queue: usize,
    /// Live access tokens.
    pub max_tokens: usize,
    /// `X-EXTERNAL-ID` values remembered for the day.
    pub max_external_ids: usize,
    pub requests_per_minute: u32,
    /// Largest amount of one payment, in hundredths of a rupiah.
    pub max_amount: u64,
    /// Seconds to wait after each failed attempt. Its length is the number of
    /// retries.
    pub retry_seconds: Vec<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_body: 64 * 1024,
            max_payments: 100,
            max_log: 100,
            max_queue: 100,
            max_tokens: 100,
            max_external_ids: 10_000,
            requests_per_minute: 600,
            max_amount: 1_000_000_000,
            retry_seconds: [2, 10, 30, 90, 210].map(|minutes| minutes * 60).to_vec(),
        }
    }
}

/// Keys and settings. `Debug` hides the secret, the keys and the seed.
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub client_id: String,
    pub client_secret: String,
    /// The app's RSA public key, PEM.
    pub app_public_key: String,
    /// Latih's RSA private key, PEM, for callbacks.
    pub provider_private_key: String,
    /// A second private key the app does not trust, for the bad signature fault.
    pub other_private_key: String,
    /// Tokens and references are made from this.
    pub seed: [u8; 32],
    /// Callbacks go to this plus the SNAP path. Without it, and without an
    /// override, a callback is logged as not sent.
    pub callback_base_url: Option<String>,
    /// Full addresses used in place of the base, by SNAP path, for example
    /// `/v1.0/qr/qr-mpm-notify`.
    pub callback_overrides: BTreeMap<String, String>,
    pub callback_signing: Signing,
    /// The only form of transaction signature accepted from the app.
    pub merchant_signing: Signing,
    /// Where Latih itself is reached, for links to its own pages.
    pub public_url: String,
    pub limits: Limits,
}

impl Config {
    /// A config with the default settings.
    pub fn new(
        client_id: String,
        client_secret: String,
        app_public_key: String,
        provider_private_key: String,
        other_private_key: String,
        seed: [u8; 32],
    ) -> Self {
        Config {
            client_id,
            client_secret,
            app_public_key,
            provider_private_key,
            other_private_key,
            seed,
            callback_base_url: None,
            callback_overrides: BTreeMap::new(),
            callback_signing: Signing::Rsa,
            merchant_signing: Signing::Hmac,
            public_url: "http://127.0.0.1:8520".into(),
            limits: Limits::default(),
        }
    }

    pub(crate) fn check(&self) -> Result<(), ConfigError> {
        let id = &self.client_id;
        if id.is_empty() || id.len() > 36 || !id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ConfigError::ClientId);
        }
        Verifier::hmac(&self.client_secret, None).map_err(ConfigError::ClientSecret)?;
        Verifier::rsa(&self.app_public_key, None).map_err(ConfigError::AppPublicKey)?;
        sign_rsa(&self.provider_private_key, "check").map_err(ConfigError::ProviderPrivateKey)?;
        sign_rsa(&self.other_private_key, "check").map_err(ConfigError::OtherPrivateKey)?;
        if self.other_private_key.trim() == self.provider_private_key.trim() {
            return Err(ConfigError::SameKeys);
        }
        let mut urls = self
            .callback_base_url
            .iter()
            .chain(self.callback_overrides.values())
            .chain([&self.public_url]);
        if !urls.all(|url| url_path(url).is_some()) {
            return Err(ConfigError::Url);
        }
        let l = &self.limits;
        let sizes = [
            l.max_body,
            l.max_payments,
            l.max_log,
            l.max_queue,
            l.max_tokens,
            l.max_external_ids,
        ];
        if sizes.contains(&0)
            || l.requests_per_minute == 0
            || l.max_amount == 0
            || l.retry_seconds.len() > 20
        {
            return Err(ConfigError::Limits);
        }
        Ok(())
    }
}

/// The path and query of an `http` or `https` URL, `/` if it has none. `None`
/// if the text is not such a URL.
pub(crate) fn url_path(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    if !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains(['#', '\\']) || url.len() > 2048 {
        return None;
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if host.is_empty() || host.contains('@') || path.starts_with('?') {
        return None;
    }
    Some(if path.is_empty() { "/" } else { path })
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("client_id", &self.client_id)
            .field("callback_signing", &self.callback_signing)
            .field("merchant_signing", &self.merchant_signing)
            .finish_non_exhaustive()
    }
}

/// Why a config cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    ClientId,
    ClientSecret(KeyError),
    AppPublicKey(KeyError),
    ProviderPrivateKey(KeyError),
    OtherPrivateKey(KeyError),
    SameKeys,
    Url,
    Limits,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::ClientId => {
                f.write_str("the client ID must be 1 to 36 printable characters")
            }
            ConfigError::ClientSecret(e) => write!(f, "client secret: {e}"),
            ConfigError::AppPublicKey(e) => write!(f, "app public key: {e}"),
            ConfigError::ProviderPrivateKey(e) => write!(f, "provider private key: {e}"),
            ConfigError::OtherPrivateKey(e) => write!(f, "other private key: {e}"),
            ConfigError::SameKeys => f.write_str("the other private key must differ"),
            ConfigError::Url => f.write_str("an address is not a plain http or https URL"),
            ConfigError::Limits => f.write_str("a limit is zero, or there are over 20 retries"),
        }
    }
}

impl std::error::Error for ConfigError {}
