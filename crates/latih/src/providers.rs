//! `latih providers`.

use crate::check::product_name;
use crate::project::kind;
use latih_sandbox::provider::{self, names, Profile};
use std::fmt::Write;

/// Each provider with its products, signing, sources and notes.
pub fn list() -> String {
    let mut out = String::from(
        "Unofficial profiles for --provider, made from public documents read on 2026-12-28.\n\
         No provider checked or certified them.\n",
    );
    for name in names() {
        let profiles: Vec<&Profile> = provider::of(name).collect();
        let products: Vec<_> = profiles.iter().map(|p| product_name(p.product)).collect();
        let signing = match provider::signing(name) {
            Some(signing) if profiles.iter().all(|p| p.signs_body) => kind(signing).to_string(),
            Some(signing) => format!("{} over clientId|X-TIMESTAMP", kind(signing)),
            None => "not stated, so Latih's default".to_string(),
        };
        let _ = writeln!(
            out,
            "\n{name}\n  products  {}\n  signing   {signing}",
            products.join(", ")
        );
        let mut sources: Vec<&str> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        for profile in &profiles {
            for source in profile.sources {
                if !sources.contains(source) {
                    sources.push(source);
                }
            }
            for note in profile.notes {
                notes.push(format!("{}: {note}", product_name(profile.product)));
            }
        }
        for source in sources {
            let _ = writeln!(out, "  source    {source}");
        }
        for note in notes {
            let _ = writeln!(out, "  note      {note}");
        }
    }
    out.push_str("\nTEST - NOT A PAYMENT\n");
    out
}

#[cfg(test)]
mod tests {
    use super::list;

    /// A developer must know what a provider's signature leaves out.
    #[test]
    fn the_list_says_how_each_provider_signs() {
        let list = list();
        for (name, signing) in [
            ("bca", "not stated, so Latih's default"),
            ("midtrans", "rsa"),
            ("doku", "hmac"),
            ("nicepay", "rsa over clientId|X-TIMESTAMP"),
        ] {
            let block = list.split(&format!("\n{name}\n")).nth(1).unwrap();
            let line = block.lines().nth(1).unwrap();
            assert_eq!(line, format!("  signing   {signing}"), "{name}");
        }
    }
}
