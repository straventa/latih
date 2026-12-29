# Latih

[English](README.md)

Latih adalah dua hal:

- **Menguji aplikasi Anda** dengan perintah `latih`: ia menjadi penyedia pembayaran dan mengirim callback yang benar dan yang salah ke aplikasi Anda.
- **Mengintegrasikan SNAP** dengan library, di Node, Go, Java, PHP, atau Rust: library menandatangani request, memakai ulang access token, serta memverifikasi dan menjawab callback. [Integrasikan SNAP dengan library](docs/guides/id/library.md).

Berlatih menerima pembayaran Indonesia sebelum go-live: QRIS dinamis, virtual account, e-wallet, dan transfer, termasuk callback yang bermasalah. Tidak perlu rekening bank.

Latih berjalan di komputer Anda dan memanggil aplikasi Anda di `localhost`, jadi tidak perlu tunnel. Hanya untuk callback SNAP, bukan format lama milik penyedia, misalnya `signature_key` Midtrans atau callback token Xendit.

Coba di browser: **https://straventa.github.io/latih/**

**TEST - NOT A PAYMENT (ini uji coba, bukan pembayaran). Tidak ada uang yang berpindah. Tidak resmi, tidak terkait dengan ASPI atau bank mana pun.** Masih tahap awal.

| Perintah | Fungsinya |
|---|---|
| `latih init` | membuat kunci uji coba, secret, dan `latih.toml` |
| `latih check` | mengirim callback yang benar dan yang salah ke aplikasi Anda, lalu melaporkan lulus atau gagal |
| `latih explain` | menjelaskan mengapa sebuah signature salah |
| `latih up` | menjadi penyedia pembayaran di komputer Anda |

Halaman ini adalah ringkasan. Penjelasan lengkapnya ada di [README berbahasa Inggris](README.md).

## Panduan

- [Integrasikan SNAP dengan library](docs/guides/id/library.md)
- [Menambahkan Latih ke aplikasi Express](docs/guides/id/express.md)
- [Menambahkan Latih ke aplikasi Laravel](docs/guides/id/laravel.md)
- [Menjalankan `latih check` di GitHub Actions](docs/guides/id/github-actions.md)
- [Memperbaiki pemeriksaan yang gagal](docs/guides/id/fix-failed-checks.md)
- [Callback per penyedia, tidak resmi](docs/providers.id.md)
- [Uji dengan mock kedua dan SDK penyedia](docs/interop.id.md)

## Memasang

Untuk Mac dengan Apple silicon, atau Linux di x86_64 atau ARM 64-bit dengan glibc 2.34 atau lebih baru, misalnya Ubuntu 22.04 atau Debian 12 (bukan Alpine). Unduh dan buka arsipnya:

```sh
case "$(uname -sm)" in
  "Darwin arm64") name=macos-arm64 ;;
  "Linux x86_64") name=linux-x86_64 ;;
  "Linux aarch64") name=linux-arm64 ;;
esac
curl -fLO "https://github.com/straventa/latih/releases/download/v0.2.0/latih-v0.2.0-$name.tar.gz"
tar -xzf "latih-v0.2.0-$name.tar.gz" latih
```

Untuk memastikan file ini memang dibangun oleh repositori ini, dengan [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify "latih-v0.2.0-$name.tar.gz" --repo straventa/latih
```

Lalu pindahkan perintahnya ke folder yang ada di `PATH`:

```sh
sudo mkdir -p /usr/local/bin && sudo mv latih /usr/local/bin/
latih --version
```

Semua file dan checksum-nya ada di [halaman rilis](https://github.com/straventa/latih/releases/tag/v0.2.0). File yang diunduh lewat browser bisa diblokir oleh macOS, karena tidak punya tanda tangan Apple; file dari `curl` tidak.

### Dengan Rust

Untuk komputer lain; belum diuji di Windows. Anda perlu Rust 1.88 atau lebih baru. Latih dibangun bersama halaman web-nya, dan ini perlu beberapa menit:

```sh
cargo install latih --locked
```

### Dari kode sumber

Untuk mengubah Latih, atau untuk memakai yang lebih baru dari rilis terakhir. Anda perlu Rust (versinya ditentukan oleh `rust-toolchain.toml`). Di dalam hasil clone repositori ini:

```sh
cargo install --locked --path crates/latih
```

Untuk halaman web `latih up`, jalankan `scripts/build-web.sh` sebelum `cargo install`; ini perlu Node 22.12 atau lebih baru. Tanpa itu, `latih up` menampilkan halaman sederhana, dan yang lainnya tetap berfungsi.

## Lima menit

Bagian ini memakai aplikasi contoh di [`examples/node-receiver`](examples/node-receiver), yang perlu Node 20 atau lebih baru. Kalau Anda memasang dari file rilis, ambil dulu kodenya: `git clone --branch v0.2.0 https://github.com/straventa/latih`. Isi `LATIH` dengan folder hasil clone Anda, di setiap terminal yang dipakai:

```sh
export LATIH=/path/to/your/clone
```

Buat kunci uji coba:

```sh
mkdir demo && cd demo
latih init
```

Buka `latih.toml` dan hapus tanda `#` di depan `reconcile_path`. Lalu jalankan aplikasi yang sengaja punya bug:

```sh
BREAK=dedupe-external-id node $LATIH/examples/node-receiver/server.mjs
```

Di terminal kedua, di folder yang sama, periksa:

```console
$ latih check
  pass         paid               2005200, 1 credit
  pass         raw-body           2005200, 1 credit
  pass         bad-signature      4015200, 0 credits
  pass         missing-signature  4005202, 0 credits
  pass         tampered-body      4015200, 0 credits
  pass         wrong-path         4015200, 0 credits
  pass         wrong-amount       4045213, 0 credits
  pass         not-paid           2005200, 0 credits
  pass         duplicate-same-id  2005200, 1 credit
  FAIL         duplicate-new-id   expected 1 credit, got 2
               Make originalReferenceNo unique, not X-EXTERNAL-ID.
  pass         concurrent         2005200, 1 credit
  pass         reordered          2005200, 1 credit
  skipped      forged-token       only for HMAC callbacks
  FAIL         late               expected 1 credit, got 2
               Credit once, whether the query or the callback tells you first.
  pass         dropped            1 credit

2 failed, 0 not checked. Unofficial test, not an ASPI or bank result.
TEST - NOT A PAYMENT
```

Hentikan aplikasi itu, jalankan lagi tanpa `BREAK`, dan tidak ada lagi yang gagal. `--product va`, `ewallet`, atau `transfer` menguji callback lainnya.

## Mengapa signature saya salah?

Simpan request ke sebuah file persis seperti saat dikirim: baris request, misalnya `POST /v1.0/qr/qr-mpm-query`, lalu header, satu baris kosong, dan body. Untuk HMAC, header-nya termasuk `Authorization: Bearer <token>`. Simpan secret di environment variable atau file:

```console
$ latih explain --request request.txt --secret-env SECRET
the body was hashed with its whitespace; minify it before hashing
Expected string to sign: POST:/v1.0/qr/qr-mpm-query:[hidden]:9afeb0f2b203f254312ec8ded441d0318b7c34c57f8695ede42d2215a30c0960:2026-01-15T10:00:00+07:00
TEST - NOT A PAYMENT
```

## Library

Untuk memverifikasi callback, menandatangani request, dan memakai ulang token di aplikasi Anda. [Panduannya](docs/guides/id/library.md) menunjukkan setiap langkah dalam lima bahasa. Library ini tidak punya HTTP client maupun alamat penyedia, dan hanya untuk SNAP.

| Bahasa | Pasang |
|---|---|
| Rust 1.88 atau lebih baru | `cargo add latih-snap --git https://github.com/straventa/latih`, belum ada di rilis 0.2.0 |
| Node 20 atau lebih baru | `npm install latih-snap` ([README](node/README.md)) |
| Go 1.26 atau lebih baru | `go get github.com/straventa/latih/go` ([README](go/README.md)) |
| Java 11 atau lebih baru | `io.github.straventa:latih-snap:0.2.0` di Maven Central ([README](java/README.md)) |
| PHP 8.2 atau lebih baru | `composer require straventa/latih-snap` ([README](php/README.md)) |

## Pemeriksaan keamanan

[![security](https://github.com/straventa/latih/actions/workflows/security.yml/badge.svg)](https://github.com/straventa/latih/actions/workflows/security.yml)

Pemindai open source berikut berjalan pada setiap push ke `main`, pada pull request, dan sekali seminggu. Pemindai hanya menemukan masalah yang sudah dikenal, dan belum ada orang luar yang meninjau kodenya.

| Yang dipindai | Alat |
|---|---|
| Kode dan workflow | CodeQL (Rust, Go, Java, JavaScript dan TypeScript, workflow; tidak termasuk PHP), Semgrep, zizmor |
| Dependensi dengan celah yang sudah dikenal | cargo-deny, Trivy, OSV-Scanner, govulncheck, `npm audit`, `composer audit` |
| Lisensi dan sumber dependensi | cargo-deny, Trivy |
| Secret | gitleaks (seluruh riwayat), Trivy |
| Dockerfile | Trivy, hadolint |

Pengaturannya, termasuk tingkat yang membuat build gagal dan apa yang dilewati, ada di [security.yml](.github/workflows/security.yml) dan [checks.yml](.github/workflows/checks.yml).

## Batasan

- Latih mengikuti dokumen SNAP yang terbuka untuk umum. Belum ada penyedia atau bank yang memeriksanya, dan belum ada callback asli yang dibandingkan. Lulus di sini bukan sertifikasi.
- Tanpa TLS. Latih hanya memanggil alamat `http`, dan hanya di komputer ini kecuali Anda menyebut host lain dengan `--allow-target`.
- `latih up` menyimpan semuanya di memori.
- Isi QR diawali `LATIH-TEST-`. Tidak ada dompet digital yang bisa membayarnya.

Lisensi: Apache 2.0.
