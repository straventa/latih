# latih

Practise Indonesian payments before going live: dynamic QRIS, virtual accounts, e-wallet and transfers, including the callbacks that go wrong. It needs no bank account.

**TEST - NOT A PAYMENT. No money moves. Unofficial, not related to ASPI or any bank.**

```sh
cargo install latih --locked
```

| Command | Does |
|---|---|
| `latih init` | makes test keys, a secret and `latih.toml` |
| `latih check` | sends your app right and wrong callbacks and reports pass or fail |
| `latih explain` | says why a signature is wrong |
| `latih up` | acts as the provider on your computer |

The [README of the repository](https://github.com/straventa/latih/blob/main/README.md) takes you through them in five minutes. It also has ready-built downloads.

A provider may use one key for all its merchants, so your app must match `originalReferenceNo` to the one the provider returned for that order, not only your own reference.
