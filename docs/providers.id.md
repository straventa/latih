# Callback per penyedia (tidak resmi)

[English](providers.md)

Latih bisa membentuk callback seperti yang digambarkan dokumen publik sebuah penyedia. **Profil ini tidak resmi.** Tidak ada penyedia yang membuat, memeriksa, atau menyertifikasinya, belum ada callback asli yang dibandingkan, dan lulus di sini bukan sertifikasi. Tidak perlu akun, dan Latih tidak pernah menghubungi penyedia.

Dokumen-dokumennya dibaca pada 2026-12-28.

## Cara memakai

```sh
latih providers
latih check --provider midtrans --product va
latih check --provider all
latih up --provider midtrans
```

Atau tulis `provider = "midtrans"` di `latih.toml`. Flag mengalahkan isi file.

- `signing` atau `callback_urls` yang Anda tulis di `latih.toml` mengalahkan profil. `latih init` membiarkan baris `signing` sebagai komentar, sehingga cara tanda tangan penyedia yang dipakai; hapus baris yang Anda tambahkan untuk kembali ke situ. Kalau keduanya berbeda, laporan akan menyebutkannya. Kunci `callback_urls` boleh berupa path SNAP atau path milik penyedia.
- Kalau penyedia tidak punya callback untuk produk itu, perintah berhenti dengan pesan dan exit code 2.
- `--provider all` menjalankan setiap penyedia yang punya produk itu dan memberi satu baris untuk masing-masing. Aplikasi Anda memverifikasi satu jenis signature, yaitu `signing` di `latih.toml` atau RSA, sehingga penyedia yang memakai jenis lain ditandai `not checked`, bukan gagal. Exit code sama seperti `check`: 1 kalau ada yang gagal, kalau tidak 2 jika ada yang tidak diperiksa.
- Di `latih up`, profil berlaku untuk callback ke aplikasi Anda: kalau `app_url` diisi, atau setelah Anda mengisi alamat callback di layar. Aplikasi demo dan produk tanpa profil mendapat path dan body bawaan Latih.
- `check` tetap mengharapkan response code sukses SNAP, juga ketika dokumen penyedia menerima 2xx apa pun atau tidak menyebut body (DOKU, VA Durianpay). Karena itu handler yang sudah benar untuk penyedia bisa gagal di sini, dan `latih up` juga mengirim ulang untuk jawabannya.

## Perbedaannya

"Bawaan" berarti callback Latih sendiri: RSA, path SNAP, dan header `Content-Type`, `X-TIMESTAMP`, `X-SIGNATURE`, `X-PARTNER-ID`, `X-EXTERNAL-ID`, `CHANNEL-ID`. Field teks tambahan yang nilainya tidak ada di dokumen diisi `LATIH-TEST`. Nominal, waktu, flag, dan teks status tambahan adalah nilai uji dari Latih. Body persisnya ada di [provider.rs](../crates/latih-sandbox/src/provider.rs).

| Penyedia | Produk | Path | Tanda tangan | Header | Body | Kirim ulang setelah | Masa berlaku bawaan | Sumber |
|---|---|---|---|---|---|---|---|---|
| `bca` | va | `/openapi/v1.0/transfer-va/payment` | bawaan (tidak dinyatakan jelas) | `CHANNEL-ID` 95231 | menambah `channelCode`, `flagAdvise`, `referenceNo` | bawaan | bawaan | [dokumen](https://developer.bca.co.id/en/Dokumentasi) |
| `midtrans` | qris, va, ewallet | bawaan | RSA | tanpa `CHANNEL-ID` untuk qris dan va | qris: `externalStoreID`, `additionalInfo.qris`; va: status di `additionalInfo`; ewallet: `userPaymentDetails` | 2, 10, 30, 90, 210 menit | QR 15 menit, VA 24 jam | [notifikasi](https://docs.midtrans.com/reference/payment-notification-api), [QRIS](https://docs.midtrans.com/reference/mpm-api-qris.md), [VA](https://docs.midtrans.com/reference/virtual-account-api-bank-transfer.md) |
| `doku` | va, ewallet | bawaan (DOKU memakai alamat yang Anda daftarkan) | HMAC | bawaan | va: field versi BRI, `additionalInfo.channel`; ewallet: tanpa waktu dan toko, isi `additionalInfo` lebih banyak | 30 menit, 6 dan 12 jam setelah kiriman pertama | bawaan | [signature](https://developers.doku.com/get-started-with-doku-api/signature-component/snap/symmetric-signature), [VA BRI](https://developers.doku.com/accept-payments/direct-api/snap/integration-guide/virtual-account/bri-virtual-account.md), [e-wallet](https://developers.doku.com/get-started-with-doku-api/notification/http-notification-sample-for-snap.md), [kirim ulang](https://developers.doku.com/get-started-with-doku-api/notification/retry-notification.md) |
| `durianpay` | qris, va | `/callback/v1.0/…` (contoh: kirimannya ke URL di dashboard) | RSA | bawaan (lihat di bawah) | qris tanpa `originalPartnerReferenceNo`; rincian dan status va di `additionalInfo` | 2, 5, 10, 90, 210 menit setelah kiriman pertama | QR 1 hari | [QRIS](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling), [VA](https://docs.durianpay.id/docs/snap-virtual-account-notify-callback-handling), [buat QR](https://docs.durianpay.id/reference/generate-qris.md) |
| `winpay` | qris, va | bawaan (Winpay mengirim callback VA ke alamat persis milik Anda) | RSA | tanpa `CHANNEL-ID` untuk va | `additionalInfo` berisi kontrak dan channel; qris tanpa `transactionStatusDesc` | 3 kali kirim; jedanya dari Latih | bawaan | [QRIS](https://docs.winpay.id/en/payments/snap-api/qris), [VA](https://docs.winpay.id/en/payments/snap-api/virtual-account), [signature](https://docs.winpay.id/en/payments/snap-api/signature-callback-validation) |
| `faspay` | qris, va | bawaan | RSA | bawaan | `additionalInfo` berisi tanggal, channel, dan merchant; va: `paymentRequestId` sama dengan nomor VA | bawaan | bawaan | [QRIS](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-qris), [VA](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account.md), [signature](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/signature-snap) |
| `nicepay` | qris, va | `/api/v1.0/…` | RSA atas `clientId\|X-TIMESTAMP`, tanpa body | `X-CLIENT-KEY`; tanpa `X-PARTNER-ID`, `X-EXTERNAL-ID`, `CHANNEL-ID` | isi `additionalInfo` lebih banyak | bawaan | QR 5 menit | [QRIS](https://docs.nicepay.co.id/nicepay-api-snap-notification-qris), [VA](https://docs.nicepay.co.id/nicepay-api-snap-notification-virtual-account.md), [buat QR](https://docs.nicepay.co.id/nicepay-api-snap-registration-qris.md) |

Karena signature NICEPAY tidak mencakup body maupun path, `raw-body`, `tampered-body` dan `wrong-path` dilewati untuk penyedia ini.

## Catatan per penyedia

"Belum terkonfirmasi" berarti halamannya tidak cukup jelas untuk mengubah kiriman Latih.

- **BCA.** Cara BCA menandatangani callback belum terkonfirmasi. Contoh BCA memuat `ORIGIN`, yang tidak dikirim Latih, dan `Authorization`, yang dikirim Latih hanya dengan HMAC. `flagAdvise` tetap `N`, padahal BCA tampaknya mengirim `Y` saat kirim ulang (belum terkonfirmasi): uji jalur itu sendiri. Notifikasi QRIS tidak bisa dibaca.
- **Midtrans.** Satu halaman menyebut virtual account masih memakai notifikasi lama non-SNAP (belum terkonfirmasi): periksa mana yang dikirim ke akun Anda. Tidak disebutkan jeda kirim ulang dihitung dari mana; Latih membacanya sebagai jeda antar kiriman, sehingga kiriman ulang terakhirnya bisa terlambat berjam-jam. Kalau circuit breaker-nya aktif, Midtrans melewati kiriman pertama. `amount` (QRIS, e-wallet) dan `originalPartnerReferenceNo` bersifat opsional di sana; Latih selalu mengirimnya.
- **DOKU.** DOKU mengirim ke alamat yang Anda daftarkan. Headernya bawaan Latih. Halaman VA BRI tampaknya memberi `CHANNEL-ID` `H2H` dan access token di `Authorization`; halaman e-wallet memberi `CHANNEL-ID` opsional, bawaannya `DH`, tanpa header `Authorization`, padahal signature-nya mencakup token (belum terkonfirmasi).
- **Durianpay.** `/callback/v1.0/…` hanya path contoh: kirimannya ke URL yang diisi di dashboard, jadi tulis URL Anda di `callback_urls`. Dokumennya tampaknya hanya menyebut `X-SIGNATURE` dan `X-TIMESTAMP` (belum terkonfirmasi): jangan bergantung pada header lain.
- **Winpay.** Callback VA dikirim ke alamat persis yang Anda daftarkan.
- **Faspay.** Body VA-nya adalah body virtual account dinamis.
- **NICEPAY.** NICEPAY memverifikasi dengan public key khusus notifikasi yang dikirim lewat email, bukan API key transaksi; di sini kunci itu milik Latih. Tabel headernya tampaknya bertentangan dengan petunjuk RSA-nya (belum terkonfirmasi); Latih mengikuti petunjuknya.

## Yang belum dicakup

- **BRI belum dikerjakan.** Halaman publiknya tidak bisa dibaca.
- Belum ada callback transfer untuk penyedia mana pun. Belum ada QRIS untuk `bca` dan `doku`, belum ada inquiry tagihan virtual account, dan e-wallet hanya untuk `midtrans` dan `doku`.
- Hanya callback yang berubah. API yang dipanggil aplikasi Anda, permintaan access token ke aplikasi Anda, dan jawaban yang diterima `check` tetap milik Latih.
- Sandbox asli membutuhkan akun Anda sendiri di penyedia tersebut. Uji di sana sebelum go live.
