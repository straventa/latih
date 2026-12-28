//! `latih up`: the provider, its delivery loop and its page.

use crate::client::{Client, SendError};
use crate::project::{self, Project};
use crate::server::{self, lock, now, Shared};
use latih_sandbox::{provider, Delivery, DeliveryResult, DemoApp, Sandbox};
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

const TOKEN_ENV: &str = "LATIH_TOKEN";
/// Deliveries of a demo-only run are never sent, so this is never called.
pub const DEMO_URL: &str = "http://demo.invalid";

pub const HELP: &str = "\
Routes:
  /v1.0/...             the SNAP API your app calls
  GET  /_latih/view     payments, requests and callbacks
  POST /_latih/command  one action as JSON, for example
                        {\"type\":\"qris\",\"action\":\"pay\",\"reference_no\":\"...\"}
  POST /_latih/demo     let the built-in demo app create something, for example
                        {\"type\":\"create_qris\",\"amount\":\"10000.00\"}
  GET  /_latih/keys     the values your app needs
  POST /_latih/signing  how callbacks are signed, for example
                        {\"signing\":\"hmac\"}
  POST /_latih/target   where callbacks go, for example
                        {\"url\":\"http://127.0.0.1:3000\"}, or null

Latih listens on 127.0.0.1. Any other --bind address, or a --public-url whose
host is not this computer, needs a token of at least 16 characters in the
environment variable LATIH_TOKEN, which the /_latih routes then expect as
`Authorization: Bearer <token>`.

Without app_url in latih.toml, the demo app answers every callback.
TEST - NOT A PAYMENT";

#[derive(clap::Args)]
pub struct Args {
    /// The settings file that `latih init` wrote
    #[arg(long, default_value = "latih.toml")]
    config: PathBuf,
    /// The address to listen on
    #[arg(long, default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
    bind: IpAddr,
    /// The port, in place of the one in latih.toml; 0 picks a free one
    #[arg(long)]
    port: Option<u16>,
    /// The address others use to reach Latih; needs LATIH_TOKEN if not local
    #[arg(long, value_name = "URL")]
    public_url: Option<String>,
    /// A host that callbacks may go to besides this computer; may be repeated
    #[arg(long, value_name = "HOST")]
    allow_target: Vec<String>,
    /// Shape callbacks as this provider's public documents describe, unofficially
    #[arg(long, value_name = "NAME")]
    provider: Option<String>,
}

/// A provider that listens but sends nothing yet.
pub struct Provider {
    pub shared: Arc<Shared>,
    pub listener: TcpListener,
    pub url: String,
}

/// The `Host` values that name this server.
fn hosts(address: SocketAddr, public_url: &str) -> Vec<String> {
    let port = address.port();
    let mut hosts = vec![
        address.to_string(),
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ];
    let public = public_url.split_once("://").map(|(_, rest)| rest);
    let public = public.and_then(|rest| rest.split('/').next());
    hosts.extend(public.map(str::to_string));
    hosts
}

/// Whether the host of `url` is this computer.
fn is_local(url: &str) -> bool {
    let uri = url.parse::<hyper::Uri>().ok();
    uri.as_ref().and_then(hyper::Uri::host).is_some_and(|host| {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    })
}

pub async fn provider(
    project: &Project,
    bind: IpAddr,
    port: u16,
    public_url: Option<String>,
    allow_target: &[String],
) -> Result<Provider, String> {
    // A tunnel or proxy can bring others to a loopback address.
    let public = public_url.as_deref().is_some_and(|url| !is_local(url));
    let token = if bind.is_loopback() && !public {
        None
    } else {
        let token = std::env::var(TOKEN_ENV).unwrap_or_default();
        if token.len() < 16 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            let who = public_url.unwrap_or_else(|| bind.to_string());
            return Err(format!(
                "{who} can be reached by others: set {TOKEN_ENV} to 16 or more characters"
            ));
        }
        Some(token)
    };
    let listener = TcpListener::bind((bind, port)).await.map_err(|e| {
        format!("cannot listen on port {port}: {e}. Stop what uses it, or change `port`")
    })?;
    let address = listener
        .local_addr()
        .map_err(|e| format!("cannot listen: {e}"))?;
    let local = SocketAddr::new(
        if bind.is_unspecified() {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            bind
        },
        address.port(),
    );
    let url = public_url.unwrap_or_else(|| format!("http://{local}"));
    let mut config = project.config(url.clone(), allow_target)?;
    // Empty when there is no app: the demo app then answers.
    let callback_url = config.callback_base_url.clone().unwrap_or_default();
    if config.callback_base_url.is_none() {
        // The demo app speaks Latih's default only. `set_target` brings the
        // provider back once the developer names an address.
        config.provider = None;
        config.callback_base_url = Some(DEMO_URL.into());
    }
    let demo = project.demo_config()?;
    let mut keys = json!({
        "client_id": config.client_id,
        "client_secret": config.client_secret,
        "provider_public_key": project.secret(project::PROVIDER_PUBLIC)?,
        "base_url": url,
    });
    if let Some(demo) = &demo {
        keys["private_key"] = demo.private_key.as_str().into();
    }
    let demo = demo
        .map(DemoApp::new)
        .transpose()
        .map_err(|e| e.to_string())?;
    let sandbox = Sandbox::new(config).map_err(|e| e.to_string())?;
    let shared = Arc::new(Shared {
        sandbox: Mutex::new(sandbox),
        demo: demo.map(Mutex::new),
        keys,
        callback_url: Mutex::new(callback_url),
        provider: project.provider.clone(),
        hosts: hosts(address, &url),
        token,
    });
    Ok(Provider {
        shared,
        listener,
        url,
    })
}

/// What a chosen provider changes, and what it does not.
fn print_provider(name: &str, project: &Project) {
    if project.settings.app_url.is_none() {
        println!(
            "No app_url: the demo app answers, with Latih's default paths and bodies, signed \
             with {}. {name}'s apply once a callback address is set.",
            project::kind(project.signing())
        );
    }
    let covered: Vec<_> = provider::of(name)
        .map(|p| crate::check::product_name(p.product))
        .collect();
    println!(
        "Unofficial {name} callbacks for {}, from public documents; not checked or \
         certified by {name}. Other products use Latih's default.",
        covered.join(", ")
    );
    if let Some(note) = project.signing_note() {
        println!("{note}");
    }
}

async fn deliver(shared: Arc<Shared>, client: Client, delivery: Delivery) {
    // Without an address of the developer's app, the demo app answers all.
    let demo_only = lock(&shared.callback_url).is_empty();
    let for_demo = demo_only || lock(&shared.sandbox).for_demo(delivery.id);
    let demo = shared.demo.as_ref().filter(|_| for_demo);
    let demo_answer = demo.map(|demo| lock(demo).answer(&delivery, now()));
    let result = match demo_answer {
        Some(result) => result,
        None => {
            let sent = client
                .send(
                    &delivery.method,
                    &delivery.url,
                    &delivery.headers.0,
                    delivery.body,
                    Duration::from_millis(delivery.timeout_ms),
                )
                .await;
            match sent {
                Ok(answer) => DeliveryResult::Answer {
                    status: answer.status,
                    body: answer.body,
                },
                Err(SendError::Timeout) => DeliveryResult::Timeout,
                Err(SendError::Failed(why)) => DeliveryResult::Failed(why),
            }
        }
    };
    lock(&shared.sandbox).delivered(delivery.id, result, now());
}

/// Sends what is due, for as long as the program runs.
async fn deliveries(shared: Arc<Shared>, client: Client) {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tick.tick().await;
        let due = {
            let mut sandbox = lock(&shared.sandbox);
            if let Some(demo) = &shared.demo {
                sandbox.set_demo_orders(lock(demo).orders());
            }
            sandbox.take_due(now())
        };
        for delivery in due {
            let call = deliver(shared.clone(), client.clone(), delivery);
            tokio::spawn(call);
        }
    }
}

/// Ctrl-C, or the signal a container is stopped with.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub async fn run(args: Args) -> Result<(), String> {
    let mut project = Project::load(&args.config)?;
    project.choose(args.provider, false)?;
    let port = args.port.unwrap_or(project.settings.port);
    let provider = provider(
        &project,
        args.bind,
        port,
        args.public_url,
        &args.allow_target,
    )
    .await?;
    let client = Client::new(args.allow_target);
    tokio::spawn(deliveries(provider.shared.clone(), client));
    println!("Latih listens on {}", provider.url);
    println!("TEST - NOT A PAYMENT. No money moves. Press Ctrl-C to stop.");
    if let Some(name) = &project.provider {
        print_provider(name, &project);
    }
    let serve = axum::serve(provider.listener, server::router(provider.shared));
    tokio::select! {
        served = serve => served.map_err(|e| format!("the server stopped: {e}")),
        () = stop_signal() => Ok(()),
    }
}
