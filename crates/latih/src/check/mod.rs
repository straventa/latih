//! `latih check`: the scenarios of `docs/plan.md`, sent to the developer's app.

mod callback;
mod judge;
mod report;

use crate::client::Client;
use crate::project::{kind, Project};
use crate::server::{self, lock, now, Shared};
use crate::up;
use callback::{Change, Sender};
use clap::ValueEnum;
use judge::{Expect, Order, Verdicts};
use latih_sandbox::{provider, Command, Product, Signing};
use report::{Row, Status};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

pub const HELP: &str = "\
Your app adds two test-only routes and names them in latih.toml. Both take and
answer JSON. Never have them in a production build: they make orders without a
login.

  create_path    POST {\"product\":\"qris\"}
                 Make one new unpaid order, the way your app really does, and
                 answer {\"partnerReferenceNo\":\"...\",\"referenceNo\":\"...\",
                 \"amount\":\"10000.00\"}. For product va, referenceNo is the
                 virtual account number. Products: qris, va, ewallet, transfer.
  probe_path     POST {\"product\":...,\"partnerReferenceNo\":...,\"referenceNo\":...}
                 Answer {\"credits\":1}: how often this order was credited.

A third route is optional and needed for the scenario `dropped`:

  reconcile_path POST, the same body as the probe. Ask the provider for the
                 status of this order, credit it if it was paid, then answer 200.

While it runs, `check` is also the provider on the port in latih.toml, so stop
`latih up` first. The scenarios `late` and `dropped` need an order that your
create route made through Latih.

Credit the order before you answer a callback; the probe is asked right after.
With --provider all, each provider that has the product is run and gets one
line. Your app verifies one kind of signature: `signing` in latih.toml, or rsa.
A provider that signs the other way is `not checked`, not failed.

Exit 0: all passed or skipped on purpose. 1: a check failed. 2: Latih could not
run, or something was not checked.
TEST - NOT A PAYMENT";

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProductArg {
    Qris,
    Va,
    #[value(alias = "debit")]
    Ewallet,
    Transfer,
}

impl ProductArg {
    pub fn name(self) -> &'static str {
        match self {
            ProductArg::Qris => "qris",
            ProductArg::Va => "va",
            ProductArg::Ewallet => "ewallet",
            ProductArg::Transfer => "transfer",
        }
    }

    fn product(self) -> Product {
        match self {
            ProductArg::Qris => Product::Qris,
            ProductArg::Va => Product::Va,
            ProductArg::Ewallet => Product::Debit,
            ProductArg::Transfer => Product::Transfer,
        }
    }
}

pub fn product_name(product: Product) -> &'static str {
    match product {
        Product::Qris => "qris",
        Product::Va => "va",
        Product::Debit => "ewallet",
        Product::Transfer => "transfer",
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Text,
    Json,
    Junit,
}

#[derive(clap::Args)]
pub struct Args {
    /// The settings file that `latih init` wrote
    #[arg(long, default_value = "latih.toml")]
    config: PathBuf,
    /// Which callback to test
    #[arg(long, value_enum, default_value_t = ProductArg::Qris)]
    product: ProductArg,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// A host your app may be on besides this computer; may be repeated
    #[arg(long, value_name = "HOST")]
    allow_target: Vec<String>,
    /// Shape callbacks as this provider's public documents describe,
    /// unofficially; `all` tries each one. See `latih providers`
    #[arg(long, value_name = "NAME")]
    provider: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    Paid,
    BadSignature,
    MissingSignature,
    TamperedBody,
    WrongPath,
    WrongAmount,
    NotPaid,
    DuplicateSameId,
    DuplicateNewId,
    Concurrent,
    Reordered,
    ForgedToken,
    Late,
    Dropped,
}

use Scenario::*;

const SCENARIOS: [Scenario; 14] = [
    Paid,
    BadSignature,
    MissingSignature,
    TamperedBody,
    WrongPath,
    WrongAmount,
    NotPaid,
    DuplicateSameId,
    DuplicateNewId,
    Concurrent,
    Reordered,
    ForgedToken,
    Late,
    Dropped,
];

impl Scenario {
    fn name(self) -> &'static str {
        match self {
            Paid => "paid",
            BadSignature => "bad-signature",
            MissingSignature => "missing-signature",
            TamperedBody => "tampered-body",
            WrongPath => "wrong-path",
            WrongAmount => "wrong-amount",
            NotPaid => "not-paid",
            DuplicateSameId => "duplicate-same-id",
            DuplicateNewId => "duplicate-new-id",
            Concurrent => "concurrent",
            Reordered => "reordered",
            ForgedToken => "forged-token",
            Late => "late",
            Dropped => "dropped",
        }
    }

    /// What to do when it fails.
    fn hint(self) -> &'static str {
        match self {
            Paid => {
                "Verify the signature over the raw body, credit the order, then answer success."
            }
            BadSignature => "Verify X-SIGNATURE with the provider's key and answer 401.",
            MissingSignature => {
                "Refuse a callback without a signature with a 4xx, without crashing."
            }
            TamperedBody => {
                "Verify the signature over the body as received, not over your own copy."
            }
            WrongPath => "Verify the signature with the path the request came to.",
            WrongAmount => "Credit only when amount and currency equal the order.",
            NotPaid => "Credit only when the status is 00.",
            DuplicateSameId | Concurrent => {
                "Allow one credit for each originalReferenceNo, with a unique key in the database."
            }
            DuplicateNewId => "Make originalReferenceNo unique, not X-EXTERNAL-ID.",
            Reordered => "Ignore an older status once an order is paid.",
            ForgedToken => {
                "Look up the access token after the signature; refuse one you never issued."
            }
            Late => "Credit once, whether the query or the callback tells you first.",
            Dropped => "Query the status of unpaid orders, as a callback may never come.",
        }
    }
}

/// The action that pays an order: QRIS and virtual account, e-wallet, transfer.
const PAY: [&str; 3] = ["pay", "approve", "complete"];

struct Run {
    product: ProductArg,
    sender: Sender,
    client: Client,
    create: String,
    probe: Option<String>,
    reconcile: Option<String>,
    provider: Arc<Shared>,
}

impl Run {
    /// Why this scenario does not apply.
    fn skipped(&self, scenario: Scenario) -> Option<&'static str> {
        match scenario {
            ForgedToken if !self.sender.hmac() => Some("only for HMAC callbacks"),
            TamperedBody | WrongPath if !self.sender.covers_body() => {
                Some("this provider's signature covers neither the body nor the path")
            }
            NotPaid | Reordered if self.product == ProductArg::Va => {
                Some("a virtual account payment has no status")
            }
            _ => None,
        }
    }

    /// Marks the order paid at the provider, sending no callback.
    fn pay_quietly(&self, order: &Order) -> Result<(), String> {
        let mut sandbox = lock(&self.provider.sandbox);
        let view = sandbox.view(now());
        let payment = view.payments.iter().find(|p| {
            p.product == self.product.product()
                && (p.reference_no == order.reference || p.partner_reference_no == order.partner)
        });
        let unknown = "the create route did not make this order through Latih";
        let payment = payment.ok_or(unknown)?;
        let pay = payment.actions.iter().find_map(|action| {
            let mut json = serde_json::to_value(action).ok()?;
            PAY.iter().any(|a| json["action"] == *a).then(|| {
                json["fault"] = "dropped".into();
                serde_json::from_value::<Command>(json).ok()
            })?
        });
        let pay = pay.ok_or("Latih cannot mark this order as paid")?;
        sandbox.command(pay, now()).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The accounts of a transfer. Both are even, so they exist (A23).
    fn accounts(&self, order: &Order) -> (String, String) {
        let view = lock(&self.provider.sandbox).view(now());
        let payment = view
            .payments
            .iter()
            .find(|p| p.product == self.product.product() && p.reference_no == order.reference);
        let account = |name: &str, other: &str| {
            let held = payment.and_then(|p| p.details[name].as_str());
            held.unwrap_or(other).to_string()
        };
        (
            account("source_account_no", "1000000000"),
            account("beneficiary_account_no", "2000000002"),
        )
    }

    /// The part of a scenario between making the order and counting credits.
    async fn act(
        &mut self,
        scenario: Scenario,
        order: &Order,
        seen: &mut Verdicts,
    ) -> Result<(), String> {
        let success = Expect::Success { repeat: false };
        let repeat = Expect::Success { repeat: true };
        let rejected = Expect::Rejected { case: 0 };
        let change = match scenario {
            BadSignature => Change::OtherKey,
            TamperedBody => Change::Body,
            WrongPath => Change::Path,
            WrongAmount => Change::Amount,
            NotPaid => Change::Status("06"),
            ForgedToken => Change::UnknownToken,
            _ => Change::None,
        };
        if matches!(scenario, Late | Dropped) {
            self.pay_quietly(order)?;
            if let Some(url) = &self.reconcile {
                judge::call_route(&self.client, url, self.product, order).await?;
            }
        }
        if scenario == Dropped {
            return Ok(());
        }
        let first = match scenario {
            MissingSignature => Change::NoSignature,
            _ => change,
        };
        let message = self.sender.message(order, first).await?;
        match scenario {
            Paid => seen.add(success, self.sender.send(&message).await),
            BadSignature | TamperedBody | WrongPath => {
                seen.add(rejected, self.sender.send(&message).await)
            }
            ForgedToken => seen.add(
                Expect::Rejected { case: 1 },
                self.sender.send(&message).await,
            ),
            WrongAmount | NotPaid => seen.add(Expect::Answered, self.sender.send(&message).await),
            MissingSignature => {
                seen.add(Expect::ClientError, self.sender.send(&message).await);
                let empty = self.sender.message(order, Change::EmptySignature).await?;
                seen.add(Expect::ClientError, self.sender.send(&empty).await);
            }
            DuplicateSameId => {
                seen.add(success, self.sender.send(&message).await);
                seen.add(repeat, self.sender.send(&message).await);
            }
            DuplicateNewId => {
                seen.add(success, self.sender.send(&message).await);
                let again = self.sender.message(order, Change::None).await?;
                seen.add(repeat, self.sender.send(&again).await);
            }
            Concurrent => {
                let calls: Vec<_> = (0..5)
                    .map(|_| tokio::spawn(self.sender.send(&message)))
                    .collect();
                for call in calls {
                    let answer = call.await.map_err(|_| "a call was lost")?;
                    seen.add(Expect::Accepted, answer);
                }
            }
            Reordered => {
                seen.add(success, self.sender.send(&message).await);
                let older = self.sender.message(order, Change::Status("03")).await?;
                seen.add(Expect::Answered, self.sender.send(&older).await);
            }
            Late => seen.add(success, self.sender.send(&message).await),
            Dropped => {}
        }
        Ok(())
    }

    async fn scenario(&mut self, scenario: Scenario) -> Row {
        if let Some(why) = self.skipped(scenario) {
            return Row::new(scenario, Status::Skipped, why);
        }
        if matches!(scenario, Late | Dropped) && self.reconcile.is_none() {
            let why = "no reconciliation route in latih.toml";
            return Row::new(scenario, Status::NotChecked, why);
        }
        let mut order = match judge::create(&self.client, &self.create, self.product).await {
            Ok(order) => order,
            Err(why) => return Row::new(scenario, Status::NotChecked, &why),
        };
        order.accounts = self.accounts(&order);
        let mut seen = Verdicts::new(self.product);
        if let Err(why) = self.act(scenario, &order, &mut seen).await {
            return Row::new(scenario, Status::NotChecked, &why);
        }
        let expected = u64::from(matches!(
            scenario,
            Paid | DuplicateSameId | DuplicateNewId | Concurrent | Reordered | Late | Dropped
        ));
        let credits = match &self.probe {
            Some(url) => judge::credits(&self.client, url, self.product, &order).await,
            None => Err("no probe route in latih.toml".into()),
        };
        seen.finish(scenario, expected, credits)
    }
}

/// Every scenario once, against the provider as it is set now.
async fn rows(run: &mut Run) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for scenario in SCENARIOS {
        let broken = rows.first().is_some_and(|paid| paid.status == Status::Fail);
        let row = if broken && run.skipped(scenario).is_none() {
            Row::new(scenario, Status::NotChecked, "`paid` failed")
        } else {
            run.scenario(scenario).await
        };
        rows.push(row);
    }
    rows
}

/// The names of `--provider all` that have this product, and those that do not.
fn covering(product: Product) -> (Vec<&'static str>, Vec<&'static str>) {
    provider::names()
        .into_iter()
        .partition(|name| provider::find(name, product).is_some())
}

pub async fn run(args: Args) -> Result<u8, String> {
    let mut project = Project::load(&args.config)?;
    project.choose(args.provider, true)?;
    let all = project.provider.as_deref() == Some("all");
    let product = args.product.product();
    let (covered, missing) = covering(product);
    if let Some(name) = &project.provider {
        if covered.is_empty() || (!all && !covered.contains(&name.as_str())) {
            let others = if covered.is_empty() {
                "no provider has it".to_string()
            } else {
                format!("these have it: {}", covered.join(", "))
            };
            return Err(format!(
                "{name} has no {} callback in Latih, so nothing was checked; {others}. \
                 Leave out the provider for Latih's default",
                args.product.name()
            ));
        }
    }
    // What the app verifies, when every provider is tried.
    let app_signing = project.settings.signing.unwrap_or(Signing::Rsa);
    let chosen = project.provider.clone();
    if all {
        project.provider = None;
    }
    let settings = &project.settings;
    let port = settings.port;
    let need = |value: &Option<String>, name: &str| {
        value
            .clone()
            .ok_or(format!("`{name}` is needed in latih.toml"))
    };
    let app = need(&settings.app_url, "app_url")?;
    let route = |path: &str| format!("{}{path}", app.trim_end_matches('/'));
    let create = route(&need(&settings.create_path, "create_path")?);
    let probe = settings.probe_path.as_deref().map(route);
    let reconcile = settings.reconcile_path.as_deref().map(route);

    let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let provider = up::provider(&project, local, port, None, &args.allow_target).await?;
    let shared = provider.shared.clone();
    let serve = axum::serve(provider.listener, server::router(provider.shared));
    tokio::spawn(async move { serve.await });

    let client = Client::new(args.allow_target);
    let mut run = Run {
        product: args.product,
        sender: Sender::new(&project, args.product, &app, client.clone())?,
        client,
        create,
        probe,
        reconcile,
        provider: shared,
    };
    if !all {
        let rows = rows(&mut run).await;
        let named = chosen.map(|name| report::Named {
            name,
            note: project.signing_note(),
        });
        let name = args.product.name();
        print!(
            "{}",
            report::write(args.format, name, named.as_ref(), &rows)
        );
        return Ok(report::exit_code(&rows));
    }

    let mut results = Vec::new();
    for name in covered {
        project.provider = Some(name.into());
        if let Some(theirs) = project.provider_signing().filter(|s| *s != app_signing) {
            let why = format!(
                "signs with {}, your app verifies {} (`signing` in latih.toml)",
                kind(theirs),
                kind(app_signing)
            );
            results.push(report::Summary::not_checked(name, why));
            continue;
        }
        // The same server and orders; only the shape of the callbacks changes.
        {
            let mut sandbox = lock(&run.provider.sandbox);
            let mut config = sandbox.config().clone();
            config.provider = Some(name.into());
            config.callback_signing = app_signing;
            sandbox.set_config(config).map_err(|e| e.to_string())?;
        }
        project.settings.signing = Some(app_signing);
        run.sender = Sender::new(&project, args.product, &app, run.client.clone())?;
        results.push(report::Summary::of(name, &rows(&mut run).await));
    }
    let name = args.product.name();
    print!(
        "{}",
        report::write_all(args.format, name, &results, &missing)
    );
    Ok(report::exit_code_all(&results))
}
