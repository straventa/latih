//! From an empty folder, with nothing but this computer: `init`, `up`, and a
//! payment of each kind made by the demo app, paid, and acknowledged.

mod common;

use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[test]
fn a_payment_of_each_kind_completes() {
    let dir = folder("offline");
    init(&dir, &[("app_url", "")]);
    let (_latih, port) = up(&dir);
    let kinds = [
        ("qris", "create_qris"),
        ("va", "create_va"),
        ("debit", "create_debit"),
        ("transfer", "create_transfer"),
    ];
    for (product, create) in kinds {
        let action = json!({ "type": create, "amount": "10000.00" });
        let (status, reply) = post(port, "/_latih/demo", &action);
        assert_eq!(status, 200, "{product}");
        let made = reply["status"].as_u64().unwrap();
        assert!((200..300).contains(&made), "{product}: {reply}");

        let payments = view(port)["payments"].clone();
        let payment = payments
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["product"] == product)
            .unwrap_or_else(|| panic!("no {product} payment"));
        let mut pay = payment["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| {
                ["pay", "approve", "complete"].contains(&a["action"].as_str().unwrap_or_default())
            })
            .unwrap_or_else(|| panic!("{product} cannot be paid"))
            .clone();
        pay["fault"] = Value::Null;
        let (status, reply) = post(port, "/_latih/command", &pay);
        assert_eq!(status, 200, "{product}: {reply}");

        let start = Instant::now();
        loop {
            let view = view(port);
            let paid = view["payments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["product"] == product && p["status"] == "00");
            let told = view["callbacks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["product"] == product && c["outcome"] == "succeeded");
            if paid && told {
                break;
            }
            assert!(start.elapsed() < LIMIT, "{product}: {view}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let (status, keys) = http(port, "GET", "/_latih/keys", &[], "");
    assert_eq!(status, 200);
    assert!(keys.contains("client_secret"));
}
