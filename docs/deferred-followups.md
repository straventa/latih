# Deferred follow-ups

Work put off on purpose. An item stays open until its "Done when" is true.

## DF-LATIH-JAVA-MAVEN-CENTRAL (open, 2026-12-28)

- **What:** publish the Java library `io.github.straventa:latih-snap` on Maven Central.
- **Why not now:** it needs a Maven Central account and a signing key, which only the owner can make. Maven Central may also charge: see "Main risks" in [plan.md](plan.md).
- **Until then:** install it from a clone, as in [java/README.md](../java/README.md).
- **To do:**
  1. Owner: make the account, confirm the namespace `io.github.straventa` and ask about cost.
  2. Owner: make the signing key.
  3. Publish with the `release` profile of `java/pom.xml`. Its signing and upload steps have never been run.
  4. Change the install steps in `java/README.md` and `README.md`, and the status in `plan.md`.
- **Done when:** a new project gets the library from Maven Central and its verifier refuses the callback `callback-rsa-path-moved-into-timestamp` of `spec/vectors.json`.

## DF-LATIH-BRI-PROFILE (open, 2026-12-28)

- **What:** `latih check --provider bri`.
- **Why not now:** BRI's public pages refuse automated reading, and Latih does not work around that. Someone has to save the pages by hand.
- **Until then:** `latih providers` does not list BRI, and [providers.md](providers.md) says so. `latih check` without a provider still tests the general SNAP callback.
- **To do:**
  1. Owner: save BRI's public SNAP pages as PDF: signature, virtual account notification and QRIS notification.
  2. Add the profile to `crates/latih-sandbox/src/provider.rs`, with a source for each difference and a note for each unclear point.
  3. Add its tests and its row in `providers.md` and `providers.id.md`.
- **Done when:** `latih check --provider bri` passes against an app written from those pages, and `latih providers` lists BRI with its sources.
