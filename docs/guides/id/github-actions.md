# Menjalankan `latih check` di GitHub Actions

[English](../github-actions.md) · [Express](express.md) · [Laravel](laravel.md) · [Memperbaiki pemeriksaan yang gagal](fix-failed-checks.md)

Dengan workflow ini, perubahan yang merusak callback pembayaran akan menggagalkan build. Tidak perlu akun, secret, atau bank: kuncinya dibuat baru setiap kali berjalan.

Workflow ini memakai aplikasi dan `latih-setup.sh` dari [panduan Express](express.md). Commit `latih-setup.sh`, `vendor/`, dan `package-lock.json`, tetapi jangan commit `.latih/`, `latih.toml`, atau `.env.latih`.

Simpan ini sebagai `.github/workflows/payments.yml`:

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

Dengan checksum itu, build berhenti kalau file yang diunduh bukan file yang Anda pilih.

## Arti hasilnya

| Exit code | Artinya | Build |
|---|---|---|
| 0 | semua pemeriksaan lulus, atau memang sengaja dilewati | lulus |
| 1 | ada pemeriksaan yang gagal; lihat [Memperbaiki pemeriksaan yang gagal](fix-failed-checks.md) | gagal |
| 2 | Latih tidak bisa berjalan, atau ada yang belum diperiksa | gagal |

`latih.xml` memakai format JUnit XML, yang bisa ditampilkan banyak alat sebagai laporan pengujian. `--format json` memberi hasil yang sama dalam bentuk JSON.

## Selain QRIS

Jalankan sekali untuk setiap produk yang dipakai aplikasi Anda, misalnya:

```yaml
      - run: latih check --product va --format junit >latih-va.xml
```

## Laravel

Build perlu salinan library-nya sendiri, karena folder hasil clone Anda tidak ada di sana. Di [aplikasi Anda](laravel.md), jalankan ini sekali, lalu commit `packages/`, `composer.json`, dan `composer.lock`:

```sh
mkdir -p packages && cp -R "$LATIH/php" packages/latih-snap
composer config repositories.latih path packages/latih-snap
composer update straventa/latih-snap
```

Di workflow, pakai langkah-langkah ini sebagai pengganti `setup-node` dan langkah dari `npm ci` sampai `check the callbacks`. Letakkan setelah `install latih`:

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

## Bahasa lain

Yang berubah hanya langkah untuk memasang dan menjalankan aplikasi. Sisanya tetap sama.
