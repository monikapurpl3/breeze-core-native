# What changed in 5

For whoever scripts against Breeze Core or writes a client. If you only use it,
[Upgrading to 5](Upgrading-to-5) is the page.

## It is a new program

4.x was rewritten from Python and kept to its shape. 5 was designed again from
what air conditioners were measured to do. One thread instead of seventeen, one
connection per unit that stays open, and nothing waits for anything except the
unit itself. How and why, with the numbers:
[DESIGN-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/DESIGN-v5.md)
and [FINDINGS-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/FINDINGS-v5.md).

## Encryption, always

- The port speaks **TLS 1.3 with X25519MLKEM768** and nothing older. The server
  makes its own certificate (P-384); you can give it yours.
- Unencrypted HTTP is only for a proxy on the same machine, or one that
  `BREEZE_PROXY` names.
- With `curl` that takes OpenSSL 3.5 or newer, and `-k` for the server's own
  certificate. On the server itself, `http://127.0.0.1:8420` works.

## Logins, version 3

A device has two keys, Ed25519 and ML-DSA-65, and logs in with both. The two
sides work out a secret that is never sent, and every request carries a counter
and a MAC made with it. [Authentication and pairing](Authentication-and-pairing)
explains it; DESIGN-v5.md has every byte.

- **Bearer tokens (v1) and signed requests (v2) control nothing any more**, unless
  `BREEZE_LEGACY=allow`. They get `426` with `auth_upgrade_required`.
- `POST /api/auth/enroll/start`, `/enroll/poll` and `/api/auth/upgrade` are gone.
  Pairing is `/api/v3/pair`, and an old login moves over with
  `/api/v3/upgrade`.
- `/api/version` says `"auth_versions": [3]`, and `v3_login` in `features`.

## For scripts: the command line

```sh
breeze-core login 192.168.1.10          # once, on the machine the script runs on
breeze-core control 'living room' heat 21
```

It has its own login, which you can take back like any other. It says what the
unit did, and what it did not accept; the exit code is 1 if it failed.

What needs no login is as it was: `/api/health` is open, and `/metrics` and
`/api/version` want the API key.

## In the API

Paths and shapes are 4.x's, unless they are here:

| | |
|---|---|
| `GET /api/units/stream?all` | new: everything a screen shows, as one `household` event, again whenever something in it changes, and an empty `devices` event when somebody was let in or put out. Without `?all`, the units' states, as before |
| `POST /api/units` | takes `midea_account` and `midea_password`, to have the server fetch the unit's key |
| `GET /api/units/scan` | `needs_key` marks a unit that is in, but without its key |
| `GET /api/units/{id}/history` | 24 hours, instead of about one |
| `GET /api/system` | has other contents: there are no workers and no four files any more |

## Settings that are gone

`AC_*`, `BREEZE_WORKERS`, `BREEZE_BG_WORKERS`, `BREEZE_KEEP_WARM`, `BREEZE_LOG`
and `BREEZE_DEBUG`. They may stay in the file: nothing reads them, with one
exception. `AC_CONFIG` or `AC_CONFIG_DIR` still tell version 5 where 4.x's files
are. `--behind-proxy` is accepted and does nothing.

## The program itself

About 8 MB on Linux, up from 2.7, because it is built for speed, contains the
post-quantum cryptography and a new web UI. It uses about as much memory while
it runs.
