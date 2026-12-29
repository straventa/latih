# Security

Latih is early work. The `latih` command is a test tool: no money moves, and it must never hold a real key or secret. The libraries are for real apps, which keep their own keys. No outside security review has been done. Scanners run in CI, listed under "Security checks" in the [README](README.md#security-checks); they find known problems only.

## Report a problem in private

Use GitHub security advisories: open the **Security** tab of this repository and choose **Report a vulnerability**. If there is no such button, open a public issue that only asks for a private way to reach the maintainer, with nothing about the problem in it.

Otherwise do not open a public issue for a security problem. Do not put real keys, tokens or callbacks of real people in a report.

Say what you did, what happened, what you expected, and which version or commit you used. There is no promised answer time and no bounty.

## What counts

- A signature that verifies but should not, or the other way round.
- A web page on another site that can read or change anything in `latih up`.
- A way to make Latih send to an address it should refuse.
- A key, secret or token in a log, a report, an error or a view.
- A crash, hang or very large memory use on input from another program.
- A weakness in the build or release jobs of this repository.

## Threat model

| Risk | What Latih does | What it does not do |
|---|---|---|
| Used to send forged callbacks to a live system | Signs only with keys it made. Calls this computer only, unless `--allow-target` names a host | Stop you from naming a live host. Never do that |
| Another web page reaches the control routes | Checks `Host` on every route, refuses another `Origin`, needs a JSON content type for commands, sends no CORS header | Protect against other programs run by users of this computer |
| Latih used to reach internal services | Follows no redirect, never calls link-local or cloud metadata addresses, connects to the address it checked | Filter what a host you allowed does |
| Control routes open on a network | Another bind address, or a `--public-url` whose host is not this computer, needs `LATIH_TOKEN` | Encrypt: there is no TLS. Use it on a trusted network only |
| Secrets in CI logs | Reports repeat no header, body or secret of the app, only 7 digit response codes | Hide `GET /_latih/keys`, which returns the keys on request |
| Test routes of your app | They are yours | Make them safe. Never put them in a production build |

The files in `.latih/` are readable by their owner only (on Windows they get the usual rights of the folder).
