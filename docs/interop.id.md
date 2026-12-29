# Uji interoperabilitas

[English](interop.md)

Latih dibandingkan dengan dua hal yang tidak ditulisnya: penyedia tiruan kedua, dan SDK publik milik para penyedia sendiri.

**Ini bukan uji terhadap penyedia yang sebenarnya.** Tidak ada permintaan yang dikirim ke penyedia atau bank mana pun, termasuk sandbox. Kesalahan yang sama pada tiruan dan Latih, atau aturan milik penyedia sebenarnya yang tidak tertulis di dokumen mana pun, tidak ditemukan di sini.

Terakhir dijalankan pada 2026-12-29, terhadap `latih` 0.3.0 rilis untuk macOS arm64. [CI](../.github/workflows/interop.yml) membangun `latih` dari repositori.

## Menjalankannya

```sh
interop/mock.sh   # Node 24, Go, JDK, serta PHP atau docker
interop/sdk.sh    # Node 24, npm, docker, openssl
```

Keduanya membangun `latih` dengan Cargo, kecuali `LATIH` menunjuk perintah yang sudah dibangun. Port yang dipakai 31200 sampai 31299.

## Penyedia tiruan kedua

[`interop/mock/provider.mjs`](../interop/mock/provider.mjs) ditulis dari halaman publik ASPI dan penyedia, dengan tautan pada setiap aturan. Berkas ini tidak membaca kode Latih atau `spec/vectors.json`. Penulisnya sudah membaca [contracts.md](contracts.md) dan [assumptions.md](assumptions.md) sebelumnya, jadi kode dan data ujinya terpisah, tetapi keduanya bisa saja salah membaca suatu halaman dengan cara yang sama.

Tiruan ini punya panggilan access token, pembuatan dan kueri untuk QRIS dinamis, virtual account, e-wallet, dan transfer, serta callback bertanda tangan untuk masing-masing, dengan RSA atau HMAC.

| Uji | Hasil |
|---|---|
| Aplikasi contoh Node menerima callback tiruan, untuk empat produk, RSA dan HMAC: dikreditkan sekali, pengulangan tidak dikreditkan lagi, pembayaran gagal tidak dikreditkan, callback yang hilang ditemukan lewat kueri status | lulus |
| Aplikasi menolak tanda tangan palsu, isi yang diubah, path yang salah, kunci lama, header yang hilang, dan jumlah yang salah | lulus |
| Pustaka Node, Go, Java, dan PHP, serta `latih explain` (Rust), pada 56 callback: yang benar diterima; yang palsu, diubah, salah path, berkunci lama, dan tanpa header ditolak | lulus |
| Permintaan yang sama ke `latih up` dan ke tiruan: status, response code, field wajib, dan tipe field | perbedaan di bawah ini, tidak ada yang lain |
| Callback dari `latih up` dan dari tiruan: header, field wajib, tipe; masing-masing diverifikasi pihak lain | tidak ada perbedaan |

Pustaka hanya memeriksa tanda tangan. Pengulangan dan jumlah salah yang ditandatangani dengan benar akan diterima; aplikasi Anda yang harus menangkapnya.

### Perbedaan yang ditemukan

| Permintaan | Latih | Tiruan | Siapa yang benar |
|---|---|---|---|
| Permintaan token dengan `X-TIMESTAMP` lama | `4017300` | `2007300` | Tidak jelas. ASPI tidak menyebut batas umur ([A4](assumptions.md)) |
| QR tanpa `partnerReferenceNo`, atau tanpa `amount` | `4004702` | `2004700` | ASPI menandai keduanya opsional. Latih sengaja lebih ketat (A27) |
| `X-EXTERNAL-ID` yang bukan angka | `2004700` | `4004701` | ASPI menyebut string angka. Latih sengaja lebih longgar (A12) |
| Membuat transfer | `202`, `2021700` atau `2021800` | `200`, `2001700` atau `2001800` | Tidak jelas. Contoh ASPI menunjukkan 200, penyedia menerima dengan 202 (A9) |
| Status virtual account dengan `inquiryRequestId` yang tidak berasal dari inquiry mana pun | `4042601` | `2002600` | Tidak jelas. ASPI tidak menyebutkannya |

Dua kesalahan ada pada tiruan dan sudah diperbaiki: referensi yang diulang dengan rincian berbeda dijawab `409 xx 01`, padahal ASPI menyebut `404 xx 18`, seperti jawaban Latih; dan tiruan mengisi kode bank pada notifikasi transfer di dalam satu bank.

## SDK milik penyedia

Setiap SDK diambil pada versi tetap dengan hash yang diperiksa, tanpa install script, dan berjalan di kontainer tanpa jaringan. Permintaannya diteruskan ke `latih up` lewat berkas. Tidak ada kode SDK di repositori ini.

| SDK | Versi, lisensi | Hasil |
|---|---|---|
| [midtrans-client](https://github.com/Midtrans/midtrans-nodejs-client) (Node) | 1.4.3, MIT | Panggilan tokennya ditolak (1). Dengan token yang diambil di luar SDK: pembuatan dan status virtual account, QRIS, dan e-wallet diterima. SDK memverifikasi tiga callback Latih |
| [midtrans-php](https://github.com/Midtrans/midtrans-php) | commit `8ed7fc5`, MIT | Panggilan tokennya ditolak (1). Dengan token yang diambil di luar SDK: tiga pembuatan diterima, tetapi isi yang memuat `/` ditolak (2). SDK memverifikasi tiga callback Latih |
| [doku-nodejs-library](https://github.com/PTNUSASATUINTIARTHA-DOKU/doku-nodejs-library) | 1.0.52, ISC | Dengan path Latih sebagai pengganti path DOKU: panggilan token diterima. Tanda tangan HMAC-nya untuk pembuatan virtual account dan e-wallet diterima. SDK memverifikasi permintaan token dan callback HMAC Latih |
| [nodejs-nicepay](https://github.com/nicepay-dev/nodejs-nicepay) | 1.2.1, MIT (`package.json` menyebut ISC) | Panggilan token, pembuatan virtual account dan QRIS diterima, tetapi hanya jika komputer memakai waktu Jakarta (3). SDK memverifikasi dua callback Latih |
| [winpay/core](https://github.com/Winpay-Integration/core-php) (PHP) | 1.0.0, commit `c107f63`, MIT | Hanya penanda tangannya: pembuatan virtual account dan QRIS yang ditandatanganinya diterima. SDK memverifikasi dua callback Latih |

Untuk setiap permintaan yang ditandatangani SDK ini, pustaka Node milik Latih memberi jawaban yang sama dengan `latih up`: yang diterima lolos verifikasi, dan isi yang salah ditolak.

Yang tidak berjalan, dan sebabnya:

1. Kedua SDK Midtrans menamai field itu `grant_type`. [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan) dan [Midtrans](https://docs.midtrans.com/reference/access-token-api) menyebut `grantType`. Latih mengikuti dokumen dan menjawab `4007302`. Untuk memakai SDK ini dengan `latih up`, ambil token sendiri lalu berikan lewat `withAccessToken`. Kami tidak tahu apa yang diterima Midtrans.
2. midtrans-php menandatangani isi dengan `/` lalu mengirimnya sebagai `\/`, sehingga tanda tangan tidak cocok dengan byte yang dikirim. Latih menjawab `4015400`.
3. nodejs-nicepay menulis waktu lokal lalu menambahkan `+07:00`. Di UTC, permintaan token menjadi tujuh jam lebih tua dan Latih menjawab `4017300`. Setel `TZ=Asia/Jakarta`.

Juga terlihat: doku-nodejs-library punya fungsi bantu, `processRequestBody`, yang juga menghapus spasi di dalam string. Panggilan yang diuji di sini tidak memakainya.

### Tidak diuji

- Durianpay: pustaka PHP resminya tidak punya panggilan SNAP, dan kami tidak menemukan yang resmi lainnya.
- Faspay: pustaka SNAP resmi yang kami temukan adalah untuk pengiriman dana, bukan QRIS dan virtual account yang profilnya ada di Latih.
- BCA: kami tidak menemukan SDK resmi. BRI untuk sementara tidak ada di Latih.
- SDK Java, Go, Python, dan PHP milik Midtrans, DOKU, dan NICEPAY yang tidak disebut di atas.
- Pembatalan, refund, penghapusan, dan inquiry tagihan, pada tiruan maupun dengan SDK.
