# Run `latih check` in GitHub Actions

[Bahasa Indonesia](id/github-actions.md) · [Express](express.md) · [Laravel](laravel.md) · [Fix a failed check](fix-failed-checks.md)

With this workflow, a change that breaks your payment callback fails the build. It needs no account, no secret and no bank: the keys are made new in each run.

It uses the app and the `latih-setup.sh` of [the Express guide](express.md). Commit `latih-setup.sh`, `vendor/` and `package-lock.json`, but not `.latih/`, `latih.toml` or `.env.latih`.

<!-- doc: also
# The keys are made again, as on a new computer.
rm -rf .latih latih.toml .env.latih shop.db
-->
Save this as `.github/workflows/payments.yml`:

<!-- doc: steps install latih -->
```yaml
name: payments
on: [push, pull_request]

permissions:
  contents: read

env:
  # Change both together. The checksum is in SHA256SUMS on the release page.
  LATIH_VERSION: v0.1.0
  LATIH_SHA256: 70c242dcf73b4b5632da65e1567d34474d06f543289a01cabe8c84289c11a6c5

jobs:
  latih:
    runs-on: ubuntu-24.04
    timeout-minutes: 30
    steps:
      - uses: actions/checkout@v7
      - uses: actions/setup-node@v7
        with:
          node-version: "24"
      - name: install latih
        run: |
          file="latih-$LATIH_VERSION-linux-x86_64.tar.gz"
          curl -fsSLO "https://github.com/straventa/latih/releases/download/$LATIH_VERSION/$file"
          echo "$LATIH_SHA256  $file" | sha256sum --check
          mkdir -p "$HOME/.local/bin"
          tar -xzf "$file" -C "$HOME/.local/bin" latih
          echo "$HOME/.local/bin" >>"$GITHUB_PATH"
      - run: npm ci
      - name: start the app
        run: |
          sh latih-setup.sh
          node --env-file=.env.latih app.js >app.log 2>&1 &
          curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:3000
      - name: check the callbacks
        run: latih check --format junit >latih.xml
      - name: show what went wrong
        if: failure()
        run: cat latih.xml app.log
      - uses: actions/upload-artifact@v7
        if: always()
        with:
          name: latih
          path: latih.xml
```

The checksum makes the build stop if the downloaded file is not the one you chose.

## What the result means

| Exit code | Meaning | The build |
|---|---|---|
| 0 | every check passed, or was skipped on purpose | passes |
| 1 | a check failed; see [Fix a failed check](fix-failed-checks.md) | fails |
| 2 | Latih could not run, or something was not checked | fails |

`latih.xml` is JUnit XML, which many tools can show as a test report. `--format json` gives the same as JSON.

## More than QRIS

Run it once for each product your app takes, for example:

<!-- doc: skip the app of the guide takes QRIS only -->
```yaml
      - run: latih check --product va --format junit >latih-va.xml
```

## Laravel

The build needs its own copy of the library, because the folder of your clone is not there. In [your app](laravel.md), run this once, then commit `packages/`, `composer.json` and `composer.lock`:

<!-- doc: part laravel -->
```sh
mkdir -p packages && cp -R "$LATIH/php" packages/latih-snap
composer config repositories.latih path packages/latih-snap
composer update straventa/latih-snap
```

In the workflow, use these steps in place of `setup-node` and those from `npm ci` to `check the callbacks`. Put them after `install latih`:

<!-- doc: also rm -rf .latih latih.toml latih.toml.bak .env vendor database/database.sqlite -->
<!-- doc: steps -->
```yaml
      - uses: shivammathur/setup-php@v2
        with:
          php-version: "8.5"
      - run: composer install --no-interaction
      - name: start the app
        run: |
          latih init
          sed -i.bak 's/^# reconcile_path/reconcile_path/' latih.toml
          cp .env.example .env
          cat >>.env <<END

          SNAP_URL=http://127.0.0.1:8520
          SNAP_CLIENT_ID=$(cat .latih/client_id)
          SNAP_CLIENT_SECRET=$(cat .latih/client_secret)
          SNAP_PRIVATE_KEY_FILE=.latih/app_private.pem
          SNAP_PROVIDER_KEY_FILE=.latih/provider_public.pem
          LATIH_TEST_ROUTES=true
          END
          touch database/database.sqlite
          php artisan key:generate
          php artisan migrate --force
          PHP_CLI_SERVER_WORKERS=6 php artisan serve --port=3000 --no-reload >app.log 2>&1 &
          curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:3000
      - name: check the callbacks
        run: latih check --format junit >latih.xml
```

<!-- doc: part -->
## Another language

Only the steps that install and start your app change. The rest stays the same.
