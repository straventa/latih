# latih-sandbox

The simulated SNAP provider of [Latih](https://github.com/straventa/latih) as a plain state machine. It opens no socket, reads no clock and makes no random numbers: your program passes these in. To run a provider on your computer, install the [`latih`](https://crates.io/crates/latih) command instead.

**TEST - NOT A PAYMENT. No money moves. Unofficial, not related to ASPI or any bank.**

```sh
cargo add latih-sandbox
```

`Sandbox` is the provider and `DemoApp` a small merchant app to try it with. How they fit together is described in [docs/design.md](https://github.com/straventa/latih/blob/main/docs/design.md).

## A rule for your own app

A provider may use one key for all its merchants, so a right signature does not say whom a callback is for. Match `originalReferenceNo` to the one the provider returned for that order, not only your own reference.
