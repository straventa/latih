//! The folder `latih init` makes: `latih.toml`, and the keys and secret in
//! `.latih/` beside it. No error here quotes what a file holds.

use latih_sandbox::{Config, DemoConfig, Signing};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const KEY_DIR: &str = ".latih";
pub const CLIENT_ID: &str = "client_id";
pub const CLIENT_SECRET: &str = "client_secret";
pub const SEED: &str = "seed";
pub const PROVIDER_PRIVATE: &str = "provider_private.pem";
pub const PROVIDER_PUBLIC: &str = "provider_public.pem";
pub const OTHER_PRIVATE: &str = "other_private.pem";
pub const APP_PRIVATE: &str = "app_private.pem";
pub const APP_PUBLIC: &str = "app_public.pem";
pub const DEFAULT_PORT: u16 = 8520;

/// `latih.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where the app listens. Callbacks go to this plus the SNAP path.
    pub app_url: Option<String>,
    pub create_path: Option<String>,
    pub probe_path: Option<String>,
    pub reconcile_path: Option<String>,
    #[serde(default = "rsa")]
    pub signing: Signing,
    #[serde(default = "default_port")]
    pub port: u16,
    /// A file with the app's own public key, in place of the one Latih made.
    pub app_public_key: Option<PathBuf>,
    /// Full callback addresses, by SNAP path.
    #[serde(default)]
    pub callback_urls: BTreeMap<String, String>,
}

fn rsa() -> Signing {
    Signing::Rsa
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

pub struct Project {
    pub settings: Settings,
    dir: PathBuf,
}

pub fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

impl Project {
    pub fn load(path: &Path) -> Result<Project, String> {
        let text = fs::read_to_string(path).map_err(|e| {
            format!(
                "cannot read {}: {e}. Run `latih init` first",
                path.display()
            )
        })?;
        let settings = toml::from_str(&text)
            .map_err(|e| format!("{} is not valid: {}", path.display(), e.message()))?;
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        Ok(Project { settings, dir })
    }

    /// One file of `.latih/`, without the line end.
    pub fn secret(&self, name: &str) -> Result<String, String> {
        let text = read(&self.dir.join(KEY_DIR).join(name))?;
        Ok(text.trim_end().to_string())
    }

    /// Whether the app signs with the key Latih made for it.
    pub fn uses_own_key(&self) -> bool {
        self.settings.app_public_key.is_none()
    }

    /// The provider's settings. `public_url` is where Latih itself is reached,
    /// and `allow_target` the hosts callbacks may go to besides loopback.
    pub fn config(&self, public_url: String, allow_target: &[String]) -> Result<Config, String> {
        let seed = self.secret(SEED)?;
        let seed = hex(&seed).ok_or("the seed in .latih/ is not 64 hex digits")?;
        let app_public = match &self.settings.app_public_key {
            Some(path) => read(&self.dir.join(path))?,
            None => self.secret(APP_PUBLIC)?,
        };
        let mut config = Config::new(
            self.secret(CLIENT_ID)?,
            self.secret(CLIENT_SECRET)?,
            app_public,
            self.secret(PROVIDER_PRIVATE)?,
            self.secret(OTHER_PRIVATE)?,
            seed,
        );
        config.callback_signing = self.settings.signing;
        config.callback_base_url = self.settings.app_url.clone();
        config.callback_overrides = self.settings.callback_urls.clone();
        config
            .allowed_callback_hosts
            .extend_from_slice(allow_target);
        config.public_url = public_url;
        Ok(config)
    }

    /// What the demo app needs, if it signs with the key Latih made.
    pub fn demo_config(&self) -> Result<Option<DemoConfig>, String> {
        if !self.uses_own_key() {
            return Ok(None);
        }
        Ok(Some(DemoConfig {
            client_id: self.secret(CLIENT_ID)?,
            client_secret: self.secret(CLIENT_SECRET)?,
            private_key: self.secret(APP_PRIVATE)?,
            provider_public_key: self.secret(PROVIDER_PUBLIC)?,
            callback_signing: self.settings.signing,
        }))
    }
}

fn hex(text: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}
