# Menjalankan `latih check` di GitHub Actions

[English](../github-actions.md) · [Express](express.md) · [Laravel](laravel.md) · [Memperbaiki pemeriksaan yang gagal](fix-failed-checks.md)

Dengan workflow ini, perubahan yang merusak callback pembayaran akan menggagalkan build. Tidak perlu akun, secret, atau bank: kuncinya dibuat baru setiap kali berjalan.

Workflow ini memakai aplikasi dan `latih-setup.sh` dari [panduan Express](express.md). Commit `latih-setup.sh`, `vendor/`, dan `package-lock.json`, tetapi jangan `.latih/`, `latih.toml`, atau `.env.latih`.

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

## Bahasa lain

Yang berubah hanya langkah untuk memasang dan menjalankan aplikasi. Untuk [Laravel](laravel.md), pasang dengan `composer install`, siapkan `.env` dan database, lalu jalankan dengan perintah dari panduan itu.
