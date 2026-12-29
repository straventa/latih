# Deferred follow-ups

Work put off on purpose. An item stays open until its "Done when" is true.

## DF-LATIH-BRI-PROFILE (open, 2026-12-28)

- **What:** `latih check --provider bri`.
- **Why not now:** BRI's public pages refuse automated reading, and Latih does not work around that. Someone has to save the pages by hand.
- **Until then:** `latih providers` does not list BRI, and [providers.md](providers.md) says so. `latih check` without a provider still tests the general SNAP callback.
- **To do:**
  1. Owner: save BRI's public SNAP pages as PDF: signature, virtual account notification and QRIS notification.
  2. Add the profile to `crates/latih-sandbox/src/provider.rs`, with a source for each difference and a note for each unclear point.
  3. Add its tests and its row in `providers.md` and `providers.id.md`.
- **Done when:** `latih check --provider bri` passes against an app written from those pages, and `latih providers` lists BRI with its sources.
