//! The folder `latih init` makes: `latih.toml`, and the keys and secret in
//! `.latih/` beside it. No error here quotes what a file holds.

use latih_sandbox::{provider, Config, DemoConfig, Signing};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const KEY_DIR: &str = ".latih";
pub const CLIENT_ID: &str = "client_id";
pub const CLIENT_SECRET: &str = "client_secret";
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
    /// Without it, the provider's signing, or RSA.
    pub signing: Option<Signing>,
    /// Shape callbacks as this provider's public documents describe.
    pub provider: Option<String>,
    #[serde(default = "default_port")]
    pub port: u16,
    /// A file with the app's own public key, in place of the one Latih made.
    pub app_public_key: Option<PathBuf>,
    /// Full callback addresses, by SNAP path.
    #[serde(default)]
    pub callback_urls: BTreeMap<String, String>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

pub struct Project {
    pub settings: Settings,
    /// The provider in use: the flag, else the one in `latih.toml`.
    pub provider: Option<String>,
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
        let settings: Settings = toml::from_str(&text)
            .map_err(|e| format!("{} is not valid: {}", path.display(), e.message()))?;
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        Ok(Project {
            provider: settings.provider.clone(),
            settings,
            dir,
        })
    }

    /// Takes the flag over `latih.toml`, and refuses a name Latih does not
    /// know. `all` is for `check` only.
    pub fn choose(&mut self, flag: Option<String>, all: bool) -> Result<(), String> {
        if flag.is_some() {
            self.provider = flag;
        }
        let Some(name) = &self.provider else {
            return Ok(());
        };
        let mut known = provider::names();
        if all {
            known.push("all");
        }
        if known.contains(&name.as_str()) {
            return Ok(());
        }
        if name == "all" {
            return Err("`all` is for `latih check` only: name one provider".into());
        }
        Err(format!(
            "there is no provider `{name}`. Known: {}",
            known.join(", ")
        ))
    }

    /// How the provider in use signs, where its documents say.
    pub fn provider_signing(&self) -> Option<Signing> {
        provider::signing(self.provider.as_deref()?)
    }

    /// `signing` in `latih.toml` beats the provider's.
    pub fn signing(&self) -> Signing {
        let own = self.settings.signing.or(self.provider_signing());
        own.unwrap_or(Signing::Rsa)
    }

    /// What to tell the developer when `latih.toml` signs another way.
    pub fn signing_note(&self) -> Option<String> {
        let name = self.provider.as_deref()?;
        let (set, theirs) = (self.settings.signing?, self.provider_signing()?);
        (set != theirs).then(|| {
            format!(
                "latih.toml sets signing = \"{}\", but {name} signs callbacks with {}. \
                 Latih uses yours; remove the line to use the provider's.",
                kind(set),
                kind(theirs)
            )
        })
    }

    /// Where a file of `.latih/` is.
    pub fn key_file(&self, name: &str) -> PathBuf {
        self.dir.join(KEY_DIR).join(name)
    }

    /// One file of `.latih/`, without the line end.
    pub fn secret(&self, name: &str) -> Result<String, String> {
        let text = read(&self.key_file(name))?;
        Ok(text.trim_end().to_string())
    }

    /// Whether the app signs with the key Latih made for it.
    pub fn uses_own_key(&self) -> bool {
        self.settings.app_public_key.is_none()
    }

    /// The provider's settings. `public_url` is where Latih itself is reached,
    /// and `allow_target` the hosts callbacks may go to besides loopback.
    pub fn config(&self, public_url: String, allow_target: &[String]) -> Result<Config, String> {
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
            // New at each start: an app that keeps its orders must never get a
            // reference number a second time.
            random()?,
        );
        config.callback_signing = self.signing();
        config.provider = self.provider.clone();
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
            callback_signing: self.signing(),
        }))
    }
}

pub fn kind(signing: Signing) -> &'static str {
    match signing {
        Signing::Rsa => "rsa",
        Signing::Hmac => "hmac",
    }
}

pub fn random() -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "the system gave no random numbers")?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn the_port_is_8520_when_none_is_set() {
        let settings: Settings = toml::from_str("").unwrap();
        assert_eq!(settings.port, 8520);
    }
}
