# Contracts

The exact routes, fields and codes the simulator is built from. Each fact comes from a public document linked next to it, restated in our own words. Where the documents are silent or disagree, the choice is a numbered row in [assumptions.md](assumptions.md), written here as A6, A7 and so on.

No provider or bank has checked this file.

## How to read it

- **app** is the developer's program. **Latih** plays the provider.
- **Required:** M mandatory, O optional, C conditional, as the source marks it. "Latih: M" means Latih is stricter than the standard.
- **Max:** longest length in characters. `16,2` means up to 16 digits before the point and 2 after. `-` means no source states one.
- **Money:** an object with `value` (String, 16,2, M) and `currency` (String, 3, M, ISO 4217). When the object is there, both are required. `value` has two decimals, for example `10000.00`. `0.00` is accepted, except for the QR amount (47), the direct debit amount (54), a transfer amount and a refund amount.
- **(composed):** the code was built from the response code rule and the generic ASPI table. Our research found no source that lists it for that service. It does not prove that none does.

## Shared parts

### Base paths

Paths are `/v1.0/...`. Some providers add their own prefix or use another version. Latih does not copy those. A prefix in front of the API, such as `/s/<id>`, is not part of the signed path (A21).

### Access token, app to Latih

Service code 73. `POST /v1.0/access-token/b2b`. The app calls it.

Request headers: `Content-Type: application/json`, `X-TIMESTAMP`, `X-CLIENT-KEY` (the client ID), `X-SIGNATURE`.

**Request body**

| Field | Type | Max | Required |
|---|---|---|---|
| `grantType` | String | - | M, always `client_credentials` |
| `additionalInfo` | Object | - | O |

**Response body**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | C, required when it fails |
| `responseMessage` | String | 150 | C, required when it fails |
| `accessToken` | String | 2048 | M |
| `tokenType` | String | - | M, `Bearer` or `Mac` |
| `expiresIn` | String | - | M, lifetime in seconds, `900` |
| `additionalInfo` | Object | - | O |

Success: `2007300` (200)

Errors: `4017300` (401) (composed), `4007301` (400) (composed), `4007302` (400) (composed)

`2007400` belongs to the B2B2C token (service 74), even where a sample shows it for this call. Token lifetime and errors: A15.

Sources: [ASPI security](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan), [ShopeePay](https://product.shopeepay.co.id/integration/api/access-token/) (search snippet), [Midtrans](https://docs.midtrans.com/reference/seamless-payment-v2), [BCA](https://developer.bca.co.id/en/Dokumentasi)

### Headers on transaction calls

| Header | Max | Required | Meaning |
|---|---|---|---|
| `Content-Type` | - | M | `application/json` |
| `Authorization` | - | C | `Bearer <access token>`; needed with HMAC |
| `X-TIMESTAMP` | 25 | M | `YYYY-MM-DDTHH:MM:SS` and an offset (A4) |
| `X-SIGNATURE` | - | M | Base64 (A1) |
| `X-PARTNER-ID` | 36 | M | partner ID (A24) |
| `X-EXTERNAL-ID` | 36 | M | numeric string, unique for the day (A12) |
| `CHANNEL-ID` | 5 | M | channel (A24) |
| `ORIGIN` or `X-ORIGIN` | - | O | caller origin (A25) |

`Authorization-Customer`, `X-DEVICE-ID`, `X-IP-ADDRESS`, `X-LATITUDE` and `X-LONGITUDE` belong to calls with a linked customer account. Latih ignores them.

Responses carry `Content-Type` and `X-TIMESTAMP`.

Sources: [ASPI security](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan), [ASPI virtual account](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account)

### Signatures

| Used for | Algorithm | String to sign |
|---|---|---|
| Token request | SHA256withRSA, caller's private key | `clientId\|X-TIMESTAMP` |
| Transaction with a token | HMAC-SHA512, client secret | `METHOD:path:accessToken:hash:X-TIMESTAMP` |
| Transaction without a token | SHA256withRSA, caller's private key (A2) | `METHOD:path:hash:X-TIMESTAMP` |

- `hash` is the lowercase hex SHA-256 of the minified body (A3, A5). With no body it is the hash of the empty string.
- `path` is the relative URL with its query (A21).
- `X-SIGNATURE` is Base64 (A1).
- App to Latih: both transaction forms are accepted (A26). A request with `Authorization` is checked as HMAC, one without as RSA. A 401 for a wrong signature gives the expected string in `additionalInfo.stringToSign`, with the access token shown as `[hidden]`. Latih to app: RSA by default (A14), or HMAC (A19, A20).

Sources: [ASPI security](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan), [Midtrans](https://docs.midtrans.com/reference/signature-generation), [DOKU](https://developers.doku.com/get-started-with-doku-api/signature-component/snap/symmetric-signature)

### Response codes

`responseCode` is 7 digits: HTTP status (3), service code (2), case code (2). Every response has `responseCode` (String, 7, M) and `responseMessage` (String, 150, M).

| HTTP and case | Meaning |
|---|---|
| 200 00 | success |
| 202 00 | accepted, still in progress |
| 400 00 / 01 / 02 | bad request / invalid field format / missing or invalid mandatory field |
| 401 00 / 01 | unauthorized or bad signature / invalid or expired token |
| 403 00 / 02 / 14 / 15 / 18 | transaction expired / amount over limit / insufficient funds / not permitted / inactive account |
| 404 00 / 01 | invalid transaction status / transaction not found |
| 404 08 / 11 / 12 | invalid merchant / invalid account / bill or virtual account not found or blocked |
| 404 13 / 14 / 19 | invalid amount / already paid / expired |
| 404 16 / 18 | partner not found / inconsistent request |
| 405 01 | operation not allowed now |
| 409 00 / 01 | `X-EXTERNAL-ID` already used / `partnerReferenceNo` already used |
| 429 00 | too many requests |
| 500 00 / 01 / 02 | general / internal / external server error |
| 504 00 | timeout |

Case 404 18 counts as **success** for intrabank and interbank transfers (17, 18), virtual account payment (25) and refunds (58, 78). It counts as **failed** for direct debit payment (54) (A8).

Sources: [ASPI virtual account](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [ASPI transfers](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/trigger-transfer), [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit)

### X-EXTERNAL-ID and references

- An `X-EXTERNAL-ID` can be used once in a day. A repeat gets `409`, the service code, `00`. The day is the calendar day in Asia/Jakarta (A12).
- A repeated `partnerReferenceNo` with a new `X-EXTERNAL-ID` gets `409 xx 01` if the request is the same, and `404 xx 18` if it differs (A13).

### Transaction status

`latestTransactionStatus` (String, 2): `00` success, `01` initiated, `02` paying, `03` pending, `04` refunded, `05` canceled, `06` failed, `07` not found. [Midtrans](https://docs.midtrans.com/reference/get-transaction-status-api) and [Durianpay](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling) add `08` expired (A6) and `09` rejected.

### Callbacks, Latih to app

Headers: `Content-Type`, `X-TIMESTAMP`, `X-SIGNATURE`, `X-PARTNER-ID`, `X-EXTERNAL-ID`, `CHANNEL-ID`, and in HMAC mode `Authorization`. The address is the callback base URL plus the path, unless overridden (A22). Retries are A17. A repeat of the same notice is A7.

In HMAC mode Latih first gets a token from the app with service 73, signed with its own RSA key (A20).

## QRIS

1. The app gets a token (73) and creates a QR (47).
2. The customer pays on the Latih screen.
3. Latih sends the notification (52). The app answers `2005200`.
4. The app can query (51) at any time. A `2005100` answer only means the query worked. The state is in `latestTransactionStatus`.
5. An unpaid QR can be cancelled (77). A paid one can be refunded (78).

`qrContent` in Latih is `LATIH-TEST-<reference>`, which no wallet can pay (see [design.md](design.md)). It is not an EMV payload.

### Generate QR

Service code 47. `POST /v1.0/qr/qr-mpm-generate`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerReferenceNo` | String | 64 | O, Latih: M (A27) |
| `amount` | Money | - | O, Latih: M (A27) |
| `feeAmount` | Money | - | O |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `storeId` | String | 64 | O |
| `terminalId` | String | 16 | O |
| `validityPeriod` | String | 25 | O, the time the QR stops being valid, ISO 8601 (A16) |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | O, Latih always sends it |
| `partnerReferenceNo` | String | 64 | O |
| `qrContent` | String | 512 | C |
| `qrUrl` | String | 256 | O |
| `qrImage` | String | - | O, Base64 image |
| `redirectUrl` | String | 512 | O |
| `merchantName` | String | 25 | O |
| `storeId` | String | 64 | O |
| `terminalId` | String | 16 | O |
| `additionalInfo` | Object | - | O |

Success: `2004700` (200). Midtrans also uses `2024700` (202) while still processing.

Errors: `4004700` (400) (composed), `4004701` (400) (composed), `4004702` (400) (composed), `4014700` (401) (composed), `4014701` (401) (composed), `4034702` (403), `4044708` (404), `4044718` (404) (composed), `4094700` (409) (composed), `4094701` (409), `4294700` (429) (composed), `5004700` (500) (composed), `5004701` (500) (composed), `5044700` (504) (composed)

Sources: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm), [Midtrans](https://docs.midtrans.com/reference/mpm-api-qris), [Winpay](https://docs.winpay.id/en/payments/snap-api/qris)

### Query payment

Service code 51. `POST /v1.0/qr/qr-mpm-query`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalReferenceNo` | String | 64 | O |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M, code of the original call, `47` |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `externalStoreId` | String | 64 | O |
| `additionalInfo` | Object | - | O |

At least one of the three `original` IDs is needed, looked up in the order listed ([Midtrans](https://docs.midtrans.com/reference/get-transaction-status-api)).

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalReferenceNo` | String | 64 | C |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M |
| `latestTransactionStatus` | String | 2 | M |
| `transactionStatusDesc` | String | 50 | O |
| `paidTime` | String | 25 | C |
| `amount` | Money | - | O |
| `feeAmount` | Money | - | O |
| `terminalId` | String | 16 | O |
| `additionalInfo` | Object | - | O |

Success: `2005100` (200)

Errors: `4005100` (400) (composed), `4005101` (400) (composed), `4005102` (400) (composed), `4015100` (401) (composed), `4015101` (401) (composed), `4035100` (403), `4045101` (404) (composed), `4045108` (404) (composed), `4095100` (409) (composed), `4295100` (429) (composed), `5005100` (500) (composed), `5005101` (500) (composed), `5045100` (504) (composed)

BCA uses `4035100` for an expired transaction. Latih answers `2005100` with status `08` (A6).

Sources: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm), [Midtrans](https://docs.midtrans.com/reference/get-transaction-status-api), [BCA](https://developer.bca.co.id/en/Dokumentasi)

### Payment notification

Service code 52. `POST /v1.0/qr/qr-mpm-notify` on the app. Latih calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalReferenceNo` | String | 64 | M |
| `originalPartnerReferenceNo` | String | 64 | O |
| `latestTransactionStatus` | String | 2 | M |
| `transactionStatusDesc` | String | 50 | O |
| `customerNumber` | String | 64 | O |
| `accountType` | String | 25 | O |
| `destinationNumber` | String | 25 | O |
| `destinationAccountName` | String | 25 | O |
| `amount` | Money | - | O |
| `sessionId` | String | 25 | O |
| `bankCode` | String | 11 | O |
| `externalStoreId` | String | 64 | O |
| `additionalInfo` | Object | - | O (Midtrans: M) |

**Response from the app**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `additionalInfo` | Object | - | O |

Success: `2005200` (200). `2025200` (202) is known from Midtrans, which may still retry it.

Errors the app may answer: `4005200` (400) (composed), `4005201` (400) (composed), `4005202` (400) (composed), `4015200` (401), `5005200` (500) (composed), `5005201` (500) (composed), `5005202` (500) (composed)

Sources: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm), [Midtrans](https://docs.midtrans.com/reference/payment-notification-api), [Durianpay](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling), [Winpay](https://docs.winpay.id/en/payments/snap-api/qris)

### Cancel payment

Service code 77. `POST /v1.0/qr/qr-mpm-cancel`. The app calls it (A28).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O (Midtrans: 36) |
| `merchantId` | String | 64 | M |
| `subMerchantId` | String | 32 | O |
| `externalStoreId` | String | 64 | O |
| `reason` | String | 256 | M |
| `amount` | Money | - | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | C |
| `originalExternalId` | String | 32 | O |
| `cancelTime` | String | 25 | C |
| `transactionDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2007700` (200)

Errors: `4007700` (400) (composed), `4007701` (400) (composed), `4007702` (400) (composed), `4017700` (401) (composed), `4017701` (401) (composed), `4047701` (404) (composed), `4047716` (404), `4057701` (405) (composed), `4097700` (409) (composed), `4297700` (429) (composed), `5007700` (500) (composed), `5007701` (500) (composed), `5047700` (504) (composed)

Sources: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm), [Midtrans](https://docs.midtrans.com/reference/cancel-api), [Winpay](https://docs.winpay.id/en/payments/snap-api/qris)

### Refund payment

Service code 78. `POST /v1.0/qr/qr-mpm-refund`. The app calls it (A29).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `merchantId` | String | 64 | O (Midtrans, DOKU: M) |
| `subMerchantId` | String | 32 | O |
| `externalStoreId` | String | 64 | O |
| `originalPartnerReferenceNo` | String | 64 | M |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `partnerRefundNo` | String | 64 | M, the app's refund reference |
| `refundAmount` | Money | - | O |
| `reason` | String | 256 | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `refundNo` | String | 64 | M |
| `partnerRefundNo` | String | 64 | O |
| `refundAmount` | Money | - | O |
| `refundTime` | String | 25 | M |
| `additionalInfo` | Object | - | O |

Success: `2007800` (200)

Errors: `4007800` (400) (composed), `4007801` (400) (composed), `4007802` (400) (composed), `4017800` (401) (composed), `4017801` (401) (composed), `4037814` (403) (composed), `4037815` (403), `4047800` (404) (composed), `4047801` (404) (composed), `4047813` (404) (composed), `4047818` (404) (composed), `4057801` (405), `4097800` (409) (composed), `4097801` (409) (composed), `4297800` (429) (composed), `5007800` (500) (composed), `5007801` (500) (composed), `5047800` (504) (composed)

Sources: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm), [Midtrans](https://docs.midtrans.com/reference/refund-api), [NICEPAY](https://docs.nicepay.co.id/en/nicepay-api-snap-refund-qris), [BCA](https://developer.bca.co.id/en/Dokumentasi)

## Virtual accounts

A virtual account number is `partnerServiceId` (8 characters, padded on the left with spaces, A11) followed by `customerNo` (digits). The spaces are part of the value.

There are two models:

- **The app creates the number.** It calls create (27). The customer pays. Latih calls payment (25) on the app with `trxId`. The app can check with status (26).
- **The app holds the bills.** The customer enters the number. Latih calls inquiry (24) on the app, then, after the customer confirms, payment (25) with `paymentRequestId` equal to `inquiryRequestId`.

Source: [ASPI virtual account](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account)

ASPI is not consistent: it gives `trxId` 64 in requests and 32 or 12 in responses, `referenceNo` 64 or 15, `feeAmount` as an array in one table and an object elsewhere, `txnDateInit` in a sample for `trxDateInit`, and `virtualAccountdata` in some samples. Latih accepts either spelling and echoes values unchanged (A30).

Shared objects:

- `billDetails[]` (at most 24): `billCode` 2, `billNo` 18, `billName` 20, `billShortName` 10, `billDescription.english` and `.indonesia` 18, `billSubCompany` 5 (C), `billAmount` Money, `billAmountLabel` 25, `billAmountValue` 25, `additionalInfo`. All O except as marked.
- `freeTexts[]` (at most 25): `english` 32, `indonesia` 32.
- `virtualAccountTrxType` (1): `C` closed amount, `O` open, `I` partial, `M` minimum paid once, `L` maximum, `N` open minimum paid many times, `X` open maximum paid many times.

### Inquiry (bill presentment)

Service code 24. `POST /v1.0/transfer-va/inquiry` on the app. Latih calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `trxDateInit` | String | 25 | O |
| `channelCode` | Number | 4 | O, ISO 18245 |
| `language` | String | 2 | O, ISO 639-1 |
| `amount` | Money | - | O, what the customer keyed in |
| `hashedSourceAccountNo` | String | 32 | C |
| `sourceBankCode` | String | 11 | C |
| `passApp` | String | 64 | O |
| `inquiryRequestId` | String | 128 | M |
| `additionalInfo` | Object | - | O |

**Response from the app**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.inquiryStatus` | String | 2 | O, `00` success, `01` failed (A10) |
| `virtualAccountData.inquiryReason.english, .indonesia` | String | 64 | O |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O, starts with 62 |
| `virtualAccountData.inquiryRequestId` | String | 128 | M, echo |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.subCompany` | String | 5 | O |
| `virtualAccountData.billDetails[]` | Array | 24 | O |
| `virtualAccountData.freeTexts[]` | Array | 25 | O |
| `virtualAccountData.virtualAccountTrxType` | String | 1 | O |
| `virtualAccountData.feeAmount` | Money | - | O |
| `additionalInfo` | Object | - | O |

Success: `2002400` (200)

Errors the app may answer: `2022400` (202), `4002400` (400), `4002401` (400), `4002402` (400), `4012400` (401), `4012401` (401), `4042412` (404), `4042413` (404), `4042414` (404), `4042419` (404), `4092400` (409), `5002400` (500), `5002401` (500), `5002402` (500), `5042400` (504)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [BCA](https://developer.bca.co.id/en/Dokumentasi), [Faspay](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account)

### Payment

Service code 25. `POST /v1.0/transfer-va/payment` on the app. Latih calls it. Some providers post to the exact address the merchant registered (A22).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `virtualAccountName` | String | 255 | O |
| `virtualAccountEmail` | String | 255 | O |
| `virtualAccountPhone` | String | 30 | O |
| `trxId` | String | 64 | C, required when the number came from create |
| `paymentRequestId` | String | 128 | M |
| `channelCode` | Number | 4 | O |
| `hashedSourceAccountNo` | String | 32 | C |
| `sourceBankCode` | String | 11 | C |
| `paidAmount` | Money | - | M |
| `cumulativePaymentAmount` | Money | - | O |
| `paidBills` | String | 6 | O, hex bit flags of the paid bills |
| `totalAmount` | Money | - | O |
| `trxDateTime` | String | 25 | O |
| `referenceNo` | String | 64 | O |
| `journalNum` | String | 6 | O |
| `paymentType` | String | 1 | O |
| `flagAdvise` | String | 1 | O, `Y` marks a retry |
| `subCompany` | String | 5 | O |
| `billDetails[]` | Array | 24 | O, plus `billReferenceNo` (Number, 15) |
| `freeTexts[]` | Array | 25 | O |
| `additionalInfo` | Object | - | O |

**Response from the app**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.paymentFlagReason.english, .indonesia` | String | 200 | O |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O |
| `virtualAccountData.trxId` | String | 32 | O |
| `virtualAccountData.paymentRequestId` | String | 128 | M |
| `virtualAccountData.paidAmount` | Money | - | O |
| `virtualAccountData.paidBills` | String | 6 | O |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.trxDateTime` | String | 25 | O |
| `virtualAccountData.referenceNo` | String | 15 | O |
| `virtualAccountData.journalNum` | String | 6 | O |
| `virtualAccountData.paymentType` | String | 1 | O |
| `virtualAccountData.flagAdvise` | String | 1 | O |
| `virtualAccountData.paymentFlagStatus` | String | 2 | O (A10) |
| `virtualAccountData.billDetails[]` | Array | 24 | O, plus `billerReferenceId` 64, `status` 2, `reason.english` and `.indonesia` 64 |
| `virtualAccountData.freeTexts[]` | Array | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2002500` (200)

Errors the app may answer: `2022500` (202), `4002500` (400), `4002501` (400), `4002502` (400), `4012500` (401), `4012501` (401), `4042512` (404), `4042513` (404), `4042514` (404), `4042518` (404), `4042519` (404), `4092500` (409), `5002500` (500), `5042500` (504)

Latih treats `4042518` as success (A8).

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [BCA](https://developer.bca.co.id/en/Dokumentasi), [Faspay](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account), [Winpay](https://docs.winpay.id/en/payments/snap-api/virtual-account)

### Inquiry status

Service code 26. `POST /v1.0/transfer-va/status`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `inquiryRequestId` | String | 128 | C (A31) |
| `paymentRequestId` | String | 128 | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.paymentFlagReason.english, .indonesia` | String | 200 | O |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.inquiryRequestId` | String | 128 | M |
| `virtualAccountData.paymentRequestId` | String | 128 | C, required once paid |
| `virtualAccountData.paidAmount` | Money | - | O |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.paidBills` | String | 6 | O |
| `virtualAccountData.trxDateTime` | String | 25 | O |
| `virtualAccountData.transactionDate` | String | 25 | O |
| `virtualAccountData.referenceNo` | String | 15 | O |
| `virtualAccountData.paymentType` | String | 1 | O |
| `virtualAccountData.flagAdvise` | String | 1 | O |
| `virtualAccountData.paymentFlagStatus` | String | 2 | O (A10) |
| `virtualAccountData.billDetails[]` | Array | 24 | O, plus `billReferenceNo`, `status`, `reason` |
| `virtualAccountData.freeTexts[]` | Array | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2002600` (200)

Errors: `4002600` (400), `4002601` (400), `4002602` (400), `4012600` (401), `4012601` (401), `4042601` (404), `4092600` (409), `4292600` (429) (composed), `5002601` (500), `5042600` (504)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [BCA](https://developer.bca.co.id/en/Dokumentasi), [DOKU](https://developers.doku.com/get-started-with-doku-api/check-status-api/snap.md)

### Create

Service code 27. `POST /v1.0/transfer-va/create-va`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | O, Latih: M (A32) |
| `customerNo` | String | 20 | O (A32) |
| `virtualAccountNo` | String | 28 | O (A32) |
| `virtualAccountName` | String | 255 | M |
| `virtualAccountEmail` | String | 255 | O |
| `virtualAccountPhone` | String | 30 | O |
| `trxId` | String | 64 | M |
| `totalAmount` | Money | - | O |
| `billDetails[]` | Array | 24 | O |
| `freeTexts[]` | Array | 25 | O |
| `virtualAccountTrxType` | String | 1 | O |
| `feeAmount` | Money | - | O |
| `expiredDate` | String | 25 | O (A16) |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O |
| `virtualAccountData.trxId` | String | 32 | M |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.billDetails[]` | Array | 24 | O |
| `virtualAccountData.freeTexts[]` | Array | 25 | O |
| `virtualAccountData.virtualAccountTrxType` | String | 1 | O |
| `virtualAccountData.feeAmount` | Money | - | O |
| `virtualAccountData.expiredDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2002700` (200)

Errors: `4002700` (400) (composed), `4002701` (400) (composed), `4002702` (400) (composed), `4012700` (401) (composed), `4012701` (401) (composed), `4042713` (404) (composed), `4042716` (404), `4042718` (404) (composed), `4092700` (409) (composed), `4092701` (409), `4292700` (429) (composed), `5002700` (500) (composed), `5042700` (504) (composed)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [Winpay](https://docs.winpay.id/en/payments/snap-api/virtual-account), [Faspay](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account)

### Update

Service code 28. `PUT /v1.0/transfer-va/update-va`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `virtualAccountName` | String | 255 | M |
| `virtualAccountEmail` | String | 255 | O |
| `virtualAccountPhone` | String | 30 | O |
| `trxId` | String | 64 | M |
| `totalAmount` | Money | - | O |
| `billDetails[]` | Array | 24 | O |
| `freeTexts[]` | Array | 25 | O |
| `virtualAccountTrxType` | String | 1 | O |
| `feeAmount` | Money | - | O |
| `expiredDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O |
| `virtualAccountData.trxId` | String | 32 | M |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.billDetails[]` | Array | 24 | O |
| `virtualAccountData.virtualAccountTrxType` | String | 1 | O |
| `virtualAccountData.feeAmount` | Money | - | O |
| `virtualAccountData.expiredDate` | String | 25 | O |
| `virtualAccountData.lastUpdateDate` | String | 25 | O |
| `virtualAccountData.paymentDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2002800` (200)

Errors: `4002800` (400) (composed), `4002801` (400) (composed), `4002802` (400) (composed), `4012800` (401) (composed), `4012801` (401) (composed), `4042812` (404) (composed), `4042813` (404) (composed), `4042814` (404) (composed), `4042819` (404) (composed), `4092800` (409) (composed), `4292800` (429) (composed), `5002800` (500) (composed), `5042800` (504) (composed)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [Durianpay SDK](https://pkg.go.dev/github.com/rahadiangg/durianpay-go/snap)

### Update status

Service code 29. `PUT /v1.0/transfer-va/update-status`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `trxId` | String | 64 | M |
| `paidStatus` | String | 1 | M, `Y` paid, `N` not paid |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O |
| `virtualAccountData.trxId` | String | 64 | M |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.virtualAccountTrxType` | String | 1 | O |
| `virtualAccountData.feeAmount` | Money | - | O |
| `virtualAccountData.expiredDate` | String | 25 | O |
| `virtualAccountData.lastUpdateDate` | String | 25 | O |
| `virtualAccountData.paymentDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2002900` (200)

Errors: `4002900` (400) (composed), `4002901` (400) (composed), `4002902` (400) (composed), `4012900` (401) (composed), `4012901` (401) (composed), `4042912` (404) (composed), `4042914` (404) (composed), `4042919` (404) (composed), `4092900` (409) (composed), `4292900` (429) (composed), `5002900` (500) (composed), `5042900` (504) (composed)

`2002900` was seen in the ASPI page only.

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [BRI](https://developers.bri.co.id/en/snap-bi/apidocs-virtual-account-briva-ws-snap-bi) (search snippet)

### Inquiry virtual account

Service code 30. `POST /v1.0/transfer-va/inquiry-va`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `trxId` | String | 64 | M |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.virtualAccountName` | String | 255 | M |
| `virtualAccountData.virtualAccountEmail` | String | 255 | O |
| `virtualAccountData.virtualAccountPhone` | String | 30 | O |
| `virtualAccountData.trxId` | String | 32 | M |
| `virtualAccountData.totalAmount` | Money | - | O |
| `virtualAccountData.billDetails[]` | Array | 24 | O |
| `virtualAccountData.freeTexts[]` | Array | 25 | O |
| `virtualAccountData.virtualAccountTrxType` | String | 1 | O |
| `virtualAccountData.feeAmount` | Money | - | O |
| `virtualAccountData.expiredDate` | String | 25 | O |
| `virtualAccountData.lastUpdateDate` | String | 25 | O |
| `virtualAccountData.paymentDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2003000` (200)

Errors: `4003000` (400) (composed), `4003001` (400) (composed), `4003002` (400) (composed), `4013000` (401) (composed), `4013001` (401) (composed), `4043001` (404), `4043012` (404) (composed), `4043019` (404) (composed), `4093000` (409) (composed), `4293000` (429) (composed), `5003000` (500) (composed), `5043000` (504) (composed)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [Winpay](https://docs.winpay.id/en/payments/snap-api/virtual-account)

### Delete

Service code 31. `DELETE /v1.0/transfer-va/delete-va`, with a JSON body. The app calls it. Winpay uses `POST`; Latih does not (A33).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerServiceId` | String | 8 | M |
| `customerNo` | String | 20 | M |
| `virtualAccountNo` | String | 28 | M |
| `trxId` | String | 64 | O (NICEPAY, Winpay, Faspay: M) |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `virtualAccountData` | Object | - | M |
| `virtualAccountData.partnerServiceId` | String | 8 | M |
| `virtualAccountData.customerNo` | String | 20 | M |
| `virtualAccountData.virtualAccountNo` | String | 28 | M |
| `virtualAccountData.trxId` | String | 12 | O (A30) |
| `additionalInfo` | Object | - | O |

Success: `2003100` (200)

Errors: `4003100` (400) (composed), `4003101` (400) (composed), `4003102` (400) (composed), `4013100` (401) (composed), `4013101` (401) (composed), `4043101` (404), `4043112` (404) (composed), `4043114` (404) (composed), `4093100` (409) (composed), `4293100` (429) (composed), `5003100` (500) (composed), `5043100` (504) (composed)

Sources: [ASPI](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/virtual-account), [NICEPAY](https://docs.nicepay.co.id/en/nicepay-api-snap-cancel-virtual-account), [Faspay](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account), [Winpay](https://docs.winpay.id/en/payments/snap-api/virtual-account)

## E-wallet and direct debit

This is the one-time redirect payment. It needs only the B2B token: no linked account ([DOKU DANA](https://developers.doku.com/accept-payments/direct-api/snap/integration-guide/e-wallet/dana)).

1. The app gets a token (73) and creates the payment (54) with return and notify addresses.
2. Latih answers with `referenceNo` and `webRedirectUrl`. Nothing is paid yet.
3. The customer approves or refuses on the simulated approval page, then goes back to the `PAY_RETURN` address. The return is not proof of payment.
4. Latih sends the notification (56). The app answers `2005600`.
5. The app can query status (55), cancel an unfinished payment (57) or refund a paid one (58).

Providers differ: Midtrans and Winpay name the list `urlParam`, DOKU also routes by `additionalInfo.channel`. Latih follows ASPI's `urlParams` (A34).

### Payment (host to host)

Service code 54. `POST /v1.0/debit/payment-host-to-host`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerReferenceNo` | String | 64 | M |
| `bankCardToken` | String | 128 | O |
| `chargeToken` | String | 40 | O |
| `otp` | String | 8 | O |
| `otpTrxCode` | String | 2 | O |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `terminalId` | String | 64 | O |
| `journeyId` | String | 64 | O |
| `amount` | Money | - | O, Latih: M (A27) |
| `urlParams[]` | Array | - | O |
| `urlParams[].url` | String | 512 | M |
| `urlParams[].type` | String | 32 | M, `PAY_RETURN` or `PAY_NOTIFY` |
| `urlParams[].isDeeplink` | String | 1 | M, `Y` or `N` |
| `externalStoreId` | String | 64 | O |
| `validUpTo` | String | 25 | O, ISO 8601 (A16) |
| `pointOfInitiation` | String | 20 | O |
| `feeType` | String | 25 | O |
| `disabledPayMethods` | String | 64 | O |
| `payOptionDetails[]` | Array | - | O |
| `payOptionDetails[].payMethod` | String | 64 | M |
| `payOptionDetails[].payOption` | String | 64 | M |
| `payOptionDetails[].transAmount` | Money | - | O |
| `payOptionDetails[].feeAmount` | Money | - | O |
| `payOptionDetails[].cardToken` | String | 64 | O |
| `payOptionDetails[].merchantToken` | String | 64 | O |
| `payOptionDetails[].additionalInfo` | Object | - | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | C, required on success |
| `partnerReferenceNo` | String | 64 | O |
| `approvalCode` | String | 20 | O |
| `appRedirectUrl` | String | 2048 | O |
| `webRedirectUrl` | String | 2048 | O |
| `additionalInfo` | Object | - | O |

Success: `2005400` (200). One ASPI sample shows 8 digits, a typo.

Errors: `4005400` (400) (composed), `4005401` (400) (composed), `4005402` (400) (composed), `4015400` (401) (composed), `4015401` (401) (composed), `4035402` (403) (composed), `4035414` (403) (composed), `4045408` (404) (composed), `4045418` (404) (composed), `4095400` (409) (composed), `4095401` (409) (composed), `4295400` (429) (composed), `5005400` (500) (composed), `5005401` (500) (composed), `5005402` (500) (composed), `5045400` (504) (composed)

Sources: [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit), [Winpay](https://docs.winpay.id/en/payments/snap-api/ewallet), [Faspay](https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-direct-debit)

### Payment status

Service code 55. `POST /v1.0/debit/status`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M, `54` |
| `transactionDate` | String | 25 | O |
| `amount` | Money | - | O |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `externalStoreId` | String | 64 | O |
| `additionalInfo` | Object | - | O |

At least one of the three `original` IDs is needed (A35).

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalReferenceNo` | String | 64 | C, required on success |
| `originalPartnerReferenceNo` | String | 64 | O |
| `approvalCode` | String | 20 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M |
| `latestTransactionStatus` | String | 2 | M |
| `transactionStatusDesc` | String | 50 | O |
| `originalResponseCode` | String | 7 | O |
| `originalResponseMessage` | String | 150 | O |
| `sessionId` | String | 25 | O |
| `requestId` | String | 25 | O |
| `refundHistory[]` | Array | - | O |
| `refundHistory[].refundNo` | String | 64 | C |
| `refundHistory[].partnerRefundNo` | String | 64 | M |
| `refundHistory[].refundAmount` | Money | - | O |
| `refundHistory[].refundStatus` | String | 2 | M, `00` success, `03` pending, `06` failed |
| `refundHistory[].refundDate` | String | 25 | C (ASPI shows two formats; Latih sends ISO 8601) |
| `refundHistory[].reason` | String | 256 | O |
| `transAmount` | Money | - | O |
| `feeAmount` | Money | - | O |
| `paidTime` | String | 25 | C |
| `additionalInfo` | Object | - | O |

Success: `2005500` (200)

Errors: `4005500` (400) (composed), `4005501` (400) (composed), `4005502` (400) (composed), `4015500` (401) (composed), `4015501` (401) (composed), `4045501` (404) (composed), `4095500` (409) (composed), `4295500` (429) (composed), `5005500` (500) (composed), `5045500` (504) (composed)

Sources: [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit), [Winpay](https://docs.winpay.id/en/payments/snap-api/ewallet)

### Payment notification

Service code 56. `POST /v1.0/debit/notify` on the app. Latih calls it (A22).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | M |
| `originalExternalId` | String | 32 | O |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `amount` | Money | - | O |
| `latestTransactionStatus` | String | 2 | M |
| `transactionStatusDesc` | String | 50 | O |
| `createdTime` | String | 25 | O |
| `finishedTime` | String | 25 | O |
| `externalStoreId` | String | 64 | O |
| `additionalInfo` | Object | - | O |

**Response from the app**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `approvalCode` | String | 20 | O |

Success: `2005600` (200)

Errors the app may answer: `4005601` (400) (composed), `4005602` (400) (composed), `4015600` (401) (composed), `4045601` (404) (composed), `5005600` (500) (composed)

Sources: [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit), [Midtrans](https://docs.midtrans.com/reference/payment-notification-api), [Winpay](https://docs.winpay.id/en/payments/snap-api/ewallet)

### Cancel

Service code 57. `POST /v1.0/debit/cancel`. The app calls it (A28).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalPartnerReferenceNo` | String | 64 | M |
| `originalReferenceNo` | String | 64 | O |
| `approvalCode` | String | 20 | O |
| `originalExternalId` | String | 32 | O |
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `reason` | String | 256 | O |
| `externalStoreId` | String | 64 | O |
| `amount` | Money | - | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | C, required on success |
| `originalExternalId` | String | 32 | O |
| `cancelTime` | String | 25 | C, required on success |
| `transactionDate` | String | 25 | O |
| `additionalInfo` | Object | - | O |

Success: `2005700` (200)

Errors: `4005700` (400) (composed), `4005701` (400) (composed), `4005702` (400) (composed), `4015700` (401) (composed), `4015701` (401) (composed), `4045700` (404) (composed), `4045701` (404) (composed), `4055701` (405) (composed), `4095700` (409) (composed), `4295700` (429) (composed), `5005700` (500) (composed), `5045700` (504) (composed)

Sources: [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit), [Midtrans](https://docs.midtrans.com/reference/cancel-api)

### Refund

Service code 58. `POST /v1.0/debit/refund`. The app calls it (A29).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `merchantId` | String | 64 | O |
| `subMerchantId` | String | 32 | O |
| `originalPartnerReferenceNo` | String | 64 | M |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `partnerRefundNo` | String | 64 | M |
| `refundAmount` | Money | - | O |
| `externalStoreId` | String | 64 | O |
| `reason` | String | 256 | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | C, required on success |
| `originalExternalId` | String | 32 | O |
| `partnerTrxId` | String | 32 | O |
| `refundNo` | String | 64 | M |
| `partnerRefundNo` | String | 64 | M |
| `refundAmount` | Money | - | O |
| `refundTime` | String | 25 | M |
| `additionalInfo` | Object | - | O |

Success: `2005800` (200)

Errors: `4005800` (400) (composed), `4005801` (400) (composed), `4005802` (400) (composed), `4015800` (401) (composed), `4015801` (401) (composed), `4035802` (403) (composed), `4035814` (403) (composed), `4035815` (403) (composed), `4045800` (404) (composed), `4045801` (404) (composed), `4045813` (404) (composed), `4045818` (404) (composed), `4095800` (409) (composed), `4095801` (409) (composed), `4295800` (429) (composed), `5005801` (500) (composed), `5045800` (504) (composed)

Sources: [ASPI direct debit](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-debit/direct-debit), [Midtrans](https://docs.midtrans.com/reference/refund-api), [DOKU DANA](https://developers.doku.com/accept-payments/direct-api/snap/integration-guide/e-wallet/dana)

## Transfers

1. The app gets a token (73).
2. It checks the destination: internal inquiry (15) for the same bank, external inquiry (16) for another.
3. It sends the transfer: intrabank (17) or interbank (18).
4. Latih answers `202` while the transfer is pending (A9). `4xx` means it failed. `5xx` or no answer means unknown: keep it pending and do not send a new transfer.
5. The app asks for the status (36), or waits for a notification.

Sources: [ASPI transfers](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/trigger-transfer), [Durianpay](https://docs.durianpay.id/docs/snap-disbursement-api-implementation)

`originatorInfos[]` (C): `originatorCustomerNo` 34, `originatorCustomerName` 100, `originatorBankCode` 11.

### Internal account inquiry

Service code 15. `POST /v1.0/account-inquiry-internal`. The app calls it (A23).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerReferenceNo` | String | 64 | O |
| `beneficiaryAccountNo` | String | 34 | M |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | O |
| `partnerReferenceNo` | String | 64 | O |
| `beneficiaryAccountName` | String | 100 | M |
| `beneficiaryAccountNo` | String | 34 | M |
| `beneficiaryAccountStatus` | String | 16 | O |
| `beneficiaryAccountType` | String | 1 | O, `D` current, `S` savings |
| `currency` | String | 3 | O |
| `additionalInfo` | Object | - | O |

Success: `2001500` (200)

Errors: `4001500` (400) (composed), `4001501` (400) (composed), `4001502` (400) (composed), `4011500` (401) (composed), `4011501` (401) (composed), `4031518` (403) (composed), `4041511` (404) (composed), `4091500` (409) (composed), `4291500` (429) (composed), `5001500` (500) (composed), `5041500` (504) (composed)

Sources: [ASPI account inquiry](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/account-inquiry), [Finpay](https://docs.finpay.id/api-reference/finpay-money/linkage/transfer-peer-to-peer-non-snap/internal-account-inquiry)

### External account inquiry

Service code 16. `POST /v1.0/account-inquiry-external`. The app calls it (A23).

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `beneficiaryBankCode` | String | 11 | M |
| `beneficiaryAccountNo` | String | 34 | M |
| `partnerReferenceNo` | String | 64 | O |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | O |
| `partnerReferenceNo` | String | 64 | O |
| `beneficiaryAccountName` | String | 100 | M |
| `beneficiaryAccountNo` | String | 34 | M |
| `beneficiaryBankCode` | String | 11 | O |
| `beneficiaryBankName` | String | 50 | O |
| `currency` | String | 3 | O |
| `additionalInfo` | Object | - | O |

Success: `2001600` (200). Durianpay also answers `2021600` (202) with an empty name.

Errors: `4001600` (400) (composed), `4001601` (400) (composed), `4001602` (400) (composed), `4011600` (401) (composed), `4011601` (401) (composed), `4041611` (404), `4091600` (409) (composed), `4291600` (429) (composed), `5001600` (500) (composed), `5041600` (504) (composed)

Sources: [ASPI account inquiry](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/account-inquiry), [Midtrans](https://docs.midtrans.com/reference/external-account-inquiry), [Durianpay](https://docs.durianpay.id/docs/snap-disbursement-api-implementation)

### Intrabank transfer

Service code 17. `POST /v1.0/transfer-intrabank`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerReferenceNo` | String | 64 | M |
| `amount` | Money | - | M |
| `beneficiaryAccountNo` | String | 34 | M |
| `beneficiaryEmail` | String | 50 | O |
| `currency` | String | 3 | O |
| `customerReference` | String | 30 | O |
| `feeType` | String | 25 | O |
| `remark` | String | 50 | O |
| `sourceAccountNo` | String | 19 | M |
| `transactionDate` | String | 25 | M |
| `originatorInfos[]` | Array | - | C |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | C, required on success |
| `partnerReferenceNo` | String | 64 | O |
| `amount` | Money | - | O |
| `beneficiaryAccountNo` | String | 34 | M |
| `currency` | String | 3 | O |
| `customerReference` | String | 30 | O |
| `sourceAccountNo` | String | 19 | O |
| `transactionDate` | String | 25 | M |
| `originatorInfos[]` | Array | - | C |
| `additionalInfo` | Object | - | O |

Success: ASPI's sample is `2001700` (200); Midtrans accepts with `2021700` (202). Latih sends `2021700` by default (A9).

Errors: `4001700` (400) (composed), `4001701` (400) (composed), `4001702` (400) (composed), `4011700` (401) (composed), `4011701` (401) (composed), `4031702` (403) (composed), `4031714` (403) (composed), `4031718` (403) (composed), `4041711` (404) (composed), `4041718` (404) (composed), `4091700` (409) (composed), `4091701` (409) (composed), `4291700` (429) (composed), `5001701` (500) (composed), `5041700` (504) (composed)

Sources: [ASPI transfers](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/trigger-transfer), [Midtrans](https://docs.midtrans.com/reference/intrabank-transfer)

### Interbank transfer

Service code 18. `POST /v1.0/transfer-interbank`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `partnerReferenceNo` | String | 64 | M |
| `amount` | Money | - | M |
| `beneficiaryAccountName` | String | 100 | M |
| `beneficiaryAccountNo` | String | 34 | M |
| `beneficiaryAddress` | String | 100 | O |
| `beneficiaryBankCode` | String | 11 | M |
| `beneficiaryBankName` | String | 50 | O |
| `beneficiaryEmail` | String | 50 | O |
| `currency` | String | 3 | O |
| `customerReference` | String | 30 | O |
| `sourceAccountNo` | String | 19 | M |
| `transactionDate` | String | 25 | M |
| `feeType` | String | 25 | O |
| `originatorInfos[]` | Array | - | C |
| `additionalInfo` | Object | - | O |

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `referenceNo` | String | 64 | C, required on success |
| `partnerReferenceNo` | String | 64 | O |
| `amount` | Money | - | O |
| `beneficiaryAccountNo` | String | 19 | M (A30) |
| `beneficiaryBankCode` | String | 11 | O |
| `sourceAccountNo` | String | 19 | O |
| `traceNo` | String | 16 | O |
| `originatorInfos[]` | Array | - | C |
| `additionalInfo` | Object | - | O |

Success: ASPI's sample is `2001800` (200); Midtrans and Durianpay accept with `2021800` (202). Latih sends `2021800` by default (A9).

Errors: `4001800` (400) (composed), `4001801` (400) (composed), `4001802` (400) (composed), `4011800` (401) (composed), `4011801` (401) (composed), `4031802` (403) (composed), `4031814` (403) (composed), `4031818` (403) (composed), `4041811` (404) (composed), `4041818` (404) (composed), `4091800` (409) (composed), `4091801` (409), `4291800` (429) (composed), `5001801` (500) (composed), `5041800` (504) (composed)

Sources: [ASPI transfers](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/trigger-transfer), [Midtrans](https://docs.midtrans.com/reference/interbank-transfer), [Durianpay](https://docs.durianpay.id/docs/snap-disbursement-api-implementation)

### Transfer status

Service code 36. `POST /v1.0/transfer/status`. The app calls it.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M, `17` or `18` |
| `transactionDate` | String | 25 | O |
| `amount` | Money | - | O |
| `additionalInfo` | Object | - | O |

At least one of the three `original` IDs is needed (A35).

**Response**

| Field | Type | Max | Required |
|---|---|---|---|
| `responseCode` | String | 7 | M |
| `responseMessage` | String | 150 | M |
| `originalReferenceNo` | String | 64 | C, present on success |
| `originalPartnerReferenceNo` | String | 64 | O |
| `originalExternalId` | String | 32 | O |
| `serviceCode` | String | 2 | M |
| `transactionDate` | String | 25 | O |
| `amount` | Money | - | O, Latih always sends it |
| `beneficiaryAccountNo` | String | 34 | M |
| `beneficiaryBankCode` | String | 11 | O |
| `currency` | String | 3 | O |
| `previousResponseCode` | String | 7 | O |
| `referenceNumber` | String | 30 | M |
| `sourceAccountNo` | String | 19 | M |
| `transactionId` | String | 8 | O |
| `latestTransactionStatus` | String | 2 | M |
| `transactionStatusDesc` | String | 50 | O |
| `additionalInfo` | Object | - | O |

Success: `2003600` (200). A failed query says nothing about the transfer.

Errors: `4003600` (400) (composed), `4003601` (400) (composed), `4003602` (400) (composed), `4013600` (401) (composed), `4013601` (401) (composed), `4043600` (404) (composed), `4043601` (404) (composed), `4043618` (404) (composed), `4093600` (409) (composed), `4293600` (429) (composed), `5003601` (500) (composed), `5043600` (504) (composed)

Sources: [ASPI status](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/transaction-status-inquiry-bank), [Midtrans](https://docs.midtrans.com/reference/transfer-status-inquiry)

### Transfer notification

ASPI defines no notification for intrabank or interbank transfers. Latih follows Durianpay's (A18). Service code 00, seen only in the `2000000` inside the body. `POST /v1.0/transfer/notify` on the app. Latih calls it.

The signature is SHA256withRSA over `METHOD:path:hash:X-TIMESTAMP`. Durianpay names only `X-SIGNATURE` and `X-TIMESTAMP`; a community SDK adds `X-PARTNER-ID`, `X-EXTERNAL-ID` and `CHANNEL-ID`.

**Request**

| Field | Type | Max | Required |
|---|---|---|---|
| `originalReferenceNo` | String | - | - |
| `originalPartnerReferenceNo` | String | - | - |
| `responseCode` | String | - | -, `2000000` even when the transfer failed |
| `responseMessage` | String | - | - |
| `amount` | Money | - | - |
| `beneficiaryAccountNo` | String | - | - |
| `beneficiaryBankCode` | String | - | - |
| `sourceAccountNo` | String | - | - |
| `additionalInfo.latestTransactionStatus` | String | - | -, `00`, `03` or `06`; this is the outcome |
| `additionalInfo.transactionStatusDesc` | String | - | - |

Response from the app: no fields are required. NICEPAY's different notification is acknowledged with `2000000`.

Success: any HTTP 200. Errors: no codes are published. Anything but HTTP 200 is retried (A17).

Sources: [Durianpay](https://docs.durianpay.id/docs/snap-disbursement-api-implementation), [Durianpay SDK](https://pkg.go.dev/github.com/rahadiangg/durianpay-go/snap)

## Not simulated

| What | Service code |
|---|---|
| Decode QR | 48 |
| QR payment host to host | 50 |
| QR status inquiry (the separate MPM service) | 53 |
| Virtual account intrabank inquiry, payment and notification | 32, 33, 34 |
| Virtual account report | 35 |
| Card and account binding, B2B2C token (74) and `Authorization-Customer` | 74 and others |
| Transfer to OTC | - |
| SKNBI transfer and notification | 75 (notification) |
| RTGS transfer and notification | 76 (notification) |
| Bulk transfer and notification | 21 (notification) |
| QR CPM, auth, capture and void | - |
| NICEPAY's [payout notification](https://docs.nicepay.co.id/en/nicepay-api-snap-payout-notification-disbursement), a different shape | 00 |
| Provider-only paths and methods, such as DOKU's prefixes and QR expire | - |
