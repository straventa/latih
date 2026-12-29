# The screens of Latih

One set of screens, three builds.

| Build | For | Reaches the simulator |
|---|---|---|
| `dist-site/` | GitHub Pages | the wasm module in the page, with a demo shop |
| `dist-local/` | `latih up` | the control routes of `docs/design.md` |
| `dist-hosted/` | the hosted sandbox, under `/s/<id>/` | the same routes under that prefix |

```sh
npm ci
npm run wasm    # builds the wasm module; needed first and after a change to the crates
npm run build
npm test        # unit tests, with a stub server around the wasm module
npm run e2e     # browser tests on the built folders; set PORT if 47821 to 47823 are used
SHOTS=/tmp/shots npm run e2e   # also pictures of every screen
```

The public site has a Library screen (`#/library/<language>`). Its step titles and code are read from
`docs/guides/library.md` and `docs/guides/id/library.md` when the site is built, so change them there.

## What the server of a build does

- `/` gives `index.html`. The address of the app ends in `/`.
- `/pay/<reference>` gives `pay.html`.
- Every other path gives that file of the build.
- Send `Content-Security-Policy: frame-ancestors 'none'` and `X-Content-Type-Options: nosniff`. The rest of the policy is in the pages.
- `.wasm` files need `Content-Type: application/wasm`.

## What the screens expect of the control routes

- `GET _latih/view`: the `View`.
- `POST _latih/command`, `signing`, `target` and, in the hosted sandbox, `check`: see the table in `docs/design.md`.
- `401` on any of them asks for the token of `latih up`, which the page then sends as `Authorization: Bearer <token>` and keeps until the tab closes.
- A refusal is a status of 400 or more with plain text, or JSON with `error` or `message`.
- `GET _latih/keys`: a JSON object of texts. These names have a label: `client_id`, `client_secret`, `private_key`, `provider_public_key`. `callback_url` fills the address form. The hosted sandbox adds `challenge_code` (the code for `/.well-known/latih-challenge`) and `session_ends_at` (ISO 8601). A name with `secret`, `private` or `token` in it is hidden until asked for.

The hosted build also serves `/`, outside a session: the start page, which calls `POST /api/sessions`. A 404 from `view` sends the page back there.

`tests/stub.ts` does all of this and is a working example.
