# Contributing

## Docs first

[`docs/contracts.md`](docs/contracts.md) and [`spec/`](spec/) are the authority. Every fact comes from a public document, and every choice the documents leave open is a numbered row in [`docs/assumptions.md`](docs/assumptions.md). If code needs something that is missing, change the document, the test and the code in the same commit. Never change an expected result only because the code gives another one.

Do not copy specification text, and use nothing from private or company material.

## Sign off your commits

Every commit needs a sign-off under the [Developer Certificate of Origin](https://developercertificate.org/):

```sh
git commit -s
```

It adds `Signed-off-by: Your Name <you@example.com>` and says that you may give this work under the licence of the project, Apache 2.0.

## Run the tests

You need Rust (`rust-toolchain.toml` picks the tools), `openssl` and Node 24 on `PATH`, and the browsers of Playwright (`cd web && npm ci && npx playwright install chromium firefox webkit`).

```sh
scripts/check.sh
```

It builds the web pages; runs their unit and browser tests; type checks, tests and dry-run builds the Worker; runs `fmt`, `clippy`, the Rust tests and the WebAssembly build; and completes one payment of each kind on the real pages of `latih up` and of the Worker under `wrangler dev`. The checks on GitHub also run `cargo deny check`, `npm audit` and a secret scan.

It does not run the libraries in other languages. After a change to one of them, to `spec/` or to the command, run `node/check.sh`, `go/check.sh`, `java/check.sh` and `php/check.sh`. Each says at its top what it needs.

## The README and the guides

Every command and code block in `README.md` and `docs/guides/` is run as a reader would run it. After a change to one of them, or to the command:

```sh
cargo build -p latih
node scripts/check-docs.mjs pages readme express laravel docker
```

`laravel` and `docker` need Docker, and ports 3000 and 8520 must be free. The top of the script explains the `<!-- doc: ... -->` comments. `docs/guides/id/` and `README.id.md` are the Indonesian translations: change them in the same commit, with the same code.

## Rules for changes

- No `unsafe` code. Input from another program must never cause a panic.
- Few dependencies, with permissive licences only.
- Plain English in every message: what is wrong and what to do.
- No secrets, real people or real companies in files. Use `.example` domains.
- A change to verification code, test vectors or release workflows needs the owner's review.

Security problems: see [SECURITY.md](SECURITY.md).
