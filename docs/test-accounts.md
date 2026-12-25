# Test accounts

In a simulated account inquiry or transfer, `beneficiaryAccountNo` chooses the result. No money moves. The source account and the bank code change nothing.

`xx` is the service code: 15 internal inquiry, 16 external inquiry, 17 intrabank transfer, 18 interbank transfer.

| Account number | Result | Inquiry | Transfer |
|---|---|---|---|
| `8000000000` | success | found | accepted, `00` at once, notification sent |
| `8000000002` | pending then success | found | accepted; the first status query says `03`, then it becomes `00` and the notification is sent |
| `8000000004` | pending then failed | found | the same, ending in `06` |
| `8000000001` | invalid account | `404 xx 11` | `404 xx 11` |
| `8000000006` | closed account | `403 15 18`, or `404 16 11` | `403 xx 18` |
| `8000000008` | insufficient funds | found | `403 xx 14` |
| `8000000010` | timeout | found | kept as `03`; `504 xx 00` after 30 seconds |
| any other ending in an even digit | exists | found | accepted and `03` until you complete or fail it |
| any other | invalid account | `404 xx 11` | `404 xx 11` |

An accepted transfer is answered `202`, or `200` if the setting `transfer_accept_status` says so. A refused one is not kept, so its `partnerReferenceNo` stays free.
