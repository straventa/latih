//! `latih explain`: why a request's signature is wrong. Keys, secrets and
//! access tokens come from files or the environment, never from a flag.

use crate::project::read;
use latih_core::{explain, Explanation, Key, Request, Signed};
use std::path::PathBuf;

pub const HELP: &str = "\
The request comes from --request, a file that holds it as sent:

  POST /v1.0/qr/qr-mpm-query
  X-TIMESTAMP: 2026-01-15T10:00:00+07:00
  X-SIGNATURE: ...
  Authorization: Bearer ...

  {\"originalReferenceNo\":\"...\"}

or from the flags. A flag wins over the file. The key decides the form: a
client secret means HMAC with an access token, a public key means RSA. A token
request (a path ending in /access-token/b2b) also needs the client ID.
Exit 0: the signature is right. 1: it is wrong. 2: it could not be checked.
TEST - NOT A PAYMENT";

#[derive(clap::Args)]
pub struct Args {
    /// A file with the request: request line, headers, empty line, body
    #[arg(long, value_name = "FILE")]
    request: Option<PathBuf>,
    #[arg(long)]
    method: Option<String>,
    /// The path and query that were requested
    #[arg(long)]
    path: Option<String>,
    /// X-TIMESTAMP
    #[arg(long)]
    timestamp: Option<String>,
    /// X-SIGNATURE
    #[arg(long)]
    signature: Option<String>,
    /// X-CLIENT-KEY, for a token request
    #[arg(long)]
    client_id: Option<String>,
    /// A file with the request body, byte for byte
    #[arg(long, value_name = "FILE")]
    body_file: Option<PathBuf>,
    /// What the signer may have put before the path
    #[arg(long, value_name = "URL")]
    base_url: Option<String>,
    /// A file with the signer's RSA public key
    #[arg(long, value_name = "FILE", conflicts_with_all = ["secret_file", "secret_env"])]
    public_key_file: Option<PathBuf>,
    /// A file with the client secret
    #[arg(long, value_name = "FILE", conflicts_with = "secret_env")]
    secret_file: Option<PathBuf>,
    /// The environment variable that holds the client secret
    #[arg(long, value_name = "NAME")]
    secret_env: Option<String>,
    /// A file with the access token
    #[arg(long, value_name = "FILE", conflicts_with = "token_env")]
    token_file: Option<PathBuf>,
    /// The environment variable that holds the access token
    #[arg(long, value_name = "NAME")]
    token_env: Option<String>,
}

/// The parts of a captured request.
#[derive(Default)]
struct Captured {
    method: Option<String>,
    path: Option<String>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Captured {
    fn header(&self, name: &str) -> Option<String> {
        let found = self
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.clone())
    }
}

/// The request line, the headers, an empty line, then the body as it is.
fn parse(bytes: &[u8]) -> Captured {
    let mut captured = Captured::default();
    let mut rest = bytes;
    let mut first = true;
    while !rest.is_empty() {
        let end = rest.iter().position(|b| *b == b'\n');
        let line = &rest[..end.unwrap_or(rest.len())];
        rest = &rest[end.map_or(rest.len(), |at| at + 1)..];
        let line = String::from_utf8_lossy(line);
        let line = line.trim_end_matches('\r');
        if first {
            let mut words = line.split_whitespace();
            captured.method = words.next().map(str::to_string);
            captured.path = words.next().map(str::to_string);
            first = false;
        } else if line.is_empty() {
            captured.body = rest.to_vec();
            break;
        } else if let Some((name, value)) = line.split_once(':') {
            captured.headers.push((name.into(), value.trim().into()));
        }
    }
    captured
}

/// A secret from a file or an environment variable.
fn secret(file: &Option<PathBuf>, env: &Option<String>) -> Result<Option<String>, String> {
    if let Some(file) = file {
        return Ok(Some(read(file)?.trim_end().to_string()));
    }
    env.as_ref()
        .map(|name| {
            std::env::var(name).map_err(|_| format!("the environment variable {name} is not set"))
        })
        .transpose()
}

pub fn run(args: Args) -> Result<u8, String> {
    let bytes = match &args.request {
        Some(path) => {
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?
        }
        None => Vec::new(),
    };
    let captured = parse(&bytes);
    let need = |value: Option<String>, what: &str| value.ok_or(format!("{what} is needed"));
    let path = need(args.path.or(captured.path.clone()), "the path (--path)")?;
    let method = args.method.or(captured.method.clone());
    let timestamp = args.timestamp.or_else(|| captured.header("X-TIMESTAMP"));
    let timestamp = need(timestamp, "X-TIMESTAMP (--timestamp)")?;
    let signature = args.signature.or_else(|| captured.header("X-SIGNATURE"));
    let signature = need(signature, "X-SIGNATURE (--signature)")?;
    let body = match &args.body_file {
        Some(file) => {
            std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?
        }
        None => captured.body.clone(),
    };
    let secret_text = secret(&args.secret_file, &args.secret_env)?;
    let public = args.public_key_file.as_deref().map(read).transpose()?;
    let key = match (&public, &secret_text) {
        (Some(public), _) => Key::RsaPublic(public),
        (None, Some(secret)) => Key::Secret(secret),
        (None, None) => return Err("a public key or a client secret is needed".into()),
    };
    let header_token = captured
        .header("Authorization")
        .and_then(|a| a.split_once(' ').map(|(_, token)| token.trim().to_string()));
    let token = secret(&args.token_file, &args.token_env)?.or(header_token);
    let client_id = args.client_id.or_else(|| captured.header("X-CLIENT-KEY"));
    let client_id_text;
    let token_text;
    let method_text;
    let signed = if path
        .split('?')
        .next()
        .unwrap_or_default()
        .ends_with("/access-token/b2b")
    {
        client_id_text = need(client_id, "the client ID (--client-id)")?;
        Signed::Token {
            client_id: &client_id_text,
        }
    } else {
        method_text = need(method, "the method (--method)")?;
        let request = Request {
            method: &method_text,
            path: &path,
            body: &body,
        };
        match key {
            Key::Secret(_) => {
                token_text = need(token, "the access token (--token-file or --token-env)")?;
                Signed::Symmetric {
                    request,
                    access_token: &token_text,
                }
            }
            Key::RsaPublic(_) => Signed::Asymmetric { request },
        }
    };
    let found = explain(
        &signed,
        &timestamp,
        &signature,
        key,
        args.base_url.as_deref(),
    )
    .map_err(|e| e.to_string())?;
    println!("{found}");
    let shown = match signed {
        Signed::Symmetric { request, .. } => Signed::Symmetric {
            request,
            access_token: "[hidden]",
        },
        other => other,
    };
    let valid = found == Explanation::Valid;
    if let Ok(string) = shown.string_to_sign(&timestamp) {
        let label = if valid { "String" } else { "Expected string" };
        println!("{label} to sign: {string}");
    }
    if valid {
        println!(
            "The sender's signature is right, so the difference is in your app: \
             compare this string with the one your app makes."
        );
    }
    println!("TEST - NOT A PAYMENT");
    Ok(u8::from(!valid))
}
