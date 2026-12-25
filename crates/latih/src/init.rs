//! `latih init`.

use crate::project::*;
use getrandom::{rand_core::UnwrapErr, SysRng};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::PrivateKey;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::Path;

const SETTINGS_FILE: &str = "latih.toml";

const SETTINGS: &str = r#"# TEST - NOT A PAYMENT. Settings of `latih check` and `latih up`.

# Where your app listens. Callbacks go to this plus the SNAP path.
app_url = "http://127.0.0.1:3000"

# Test-only routes your app adds for `latih check`. See `latih check --help`.
create_path = "/latih/create"
probe_path = "/latih/probe"
# reconcile_path = "/latih/reconcile"

# How callbacks are signed: "rsa" or "hmac".
signing = "rsa"

# Where Latih listens, on 127.0.0.1.
port = 8520

# To use your app's own key pair, name the file with its public key.
# app_public_key = "public.pem"

# Full addresses for callbacks your app serves on other paths.
# [callback_urls]
# "/v1.0/qr/qr-mpm-notify" = "http://127.0.0.1:3000/payments/notify"
"#;

fn random() -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "the system gave no random numbers")?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A new RSA key pair in PEM: private, then public.
fn key_pair() -> Result<(String, String), String> {
    let failed = |_| "cannot make an RSA key".to_string();
    let key = PrivateKey::new(&mut UnwrapErr(SysRng), 2048).map_err(failed)?;
    let private = key.to_pkcs8_pem(LineEnding::LF);
    let public = key.as_public_key().to_public_key_pem(LineEnding::LF);
    match (private, public) {
        (Ok(private), Ok(public)) => Ok((private.to_string(), public)),
        _ => Err("cannot write an RSA key".into()),
    }
}

/// Makes a file only its owner can read. It never replaces one.
fn create(path: &Path, text: &str) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub fn run() -> Result<(), String> {
    for path in [SETTINGS_FILE, KEY_DIR] {
        if Path::new(path).symlink_metadata().is_ok() {
            return Err(format!("{path} is already here; nothing was changed"));
        }
    }
    let (app_private, app_public) = key_pair()?;
    let (provider_private, provider_public) = key_pair()?;
    let (other_private, _) = key_pair()?;
    let client_id = format!("latih-{}", hex(&random()?[..6]));

    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(KEY_DIR)
        .map_err(|e| format!("cannot make {KEY_DIR}: {e}"))?;
    let files = [
        (".gitignore", "*\n".to_string()),
        (CLIENT_ID, format!("{client_id}\n")),
        (CLIENT_SECRET, format!("{}\n", hex(&random()?))),
        (SEED, format!("{}\n", hex(&random()?))),
        (APP_PRIVATE, app_private),
        (APP_PUBLIC, app_public),
        (PROVIDER_PRIVATE, provider_private),
        (PROVIDER_PUBLIC, provider_public),
        (OTHER_PRIVATE, other_private),
    ];
    let written = files
        .iter()
        .try_for_each(|(name, text)| create(&Path::new(KEY_DIR).join(name), text))
        .and_then(|()| create(Path::new(SETTINGS_FILE), SETTINGS));
    if written.is_err() {
        // Made just now, so nothing of the developer's is removed.
        let _ = fs::remove_dir_all(KEY_DIR);
    }
    written?;

    println!(
        "Wrote latih.toml and {KEY_DIR}/ (test keys and a secret; do not commit them).

Values your app needs:
  provider base URL    http://127.0.0.1:{DEFAULT_PORT}
  client ID            {client_id}
  client secret        in {KEY_DIR}/{CLIENT_SECRET}
  its private key      in {KEY_DIR}/{APP_PRIVATE}
  Latih's public key   in {KEY_DIR}/{PROVIDER_PUBLIC}

Next: add the test routes (see `latih check --help`), then run `latih check`.
TEST - NOT A PAYMENT"
    );
    Ok(())
}
