# Breeze Core v5: design

A new codebase, not 4.x tidied up. 4.x's crates stay in this branch only as
the reference the new ones are tested against, and go when that is done.
Linux (the main distributions) and Windows first; every other port after
5.0.0. `main` stays 4.x. What was measured on the way is in
[FINDINGS-v5.md](FINDINGS-v5.md).

## What it is for

1. **Nobody waits for more than the air conditioner itself.** What is known is
   shown at once; a change is one exchange with the unit.
2. **v3 logins**: TLS 1.3 with post-quantum key exchange, and a device
   identity that survives either half of its cryptography being broken.
3. **A pain-free way over** from 4.x, for the people using it, and no further
   than that: old behaviour is a layer at the edge, never a reason for how the
   inside works.

## What a unit is like

Measured on three real units, 2026-12-29. Everything in `breeze-unit` that
waits, waits because of a line in this table.

| | |
|---|---|
| connecting, the handshake | 5 ms, 50 ms (the handshake now and then 1 s) |
| after the handshake | deaf for just over 500 ms, and a request sent in that time is lost **and starts it again**. 4.x waited 1000 |
| a read or a change | 718 ms, 98 % within 713-760; the rest one cycle later, about 1 % never |
| several requests at once | answered one per 718 ms, in order, across connections too: nothing is parallel |
| the answer to a change | is the new state. Reading it back is a wasted 718 ms |
| silence | the unit hangs up after 30 s |

So the time a person waits is a number of exchanges times 718 ms, plus a
connection if there is none. Code speed is worth having and is measured, but
it is microseconds here: 4.4.0 used 17.5 s of processor time in five days.

| from a tap to the unit having done it | 4.4.0, from its own waits | v5, measured on a real unit |
|---|---|---|
| server idle for more than half an hour | ~2.5 s | 0.75 s |
| state older than 10 s | ~1.45 s | 0.75 s |
| state fresh | 0.72 s | 0.75 s |
| the first state after the server starts | ~1.8 s | 1.35 s |

Through the web UI, on a real unit, from the tap: on the screen at once, done
by the unit after 0.78 s, and on another browser's screen in the same moment.

Of 22 changes in a row, 20 took 741-758 ms, one 803 and one, where the unit
ignored a request, 2.2 s. A change that meets a routine read waits for it
first: at most one exchange, about one time in thirteen.

## Shape

- **`breeze-unit`** (exists): the wire format without allocation, and the
  connection as a state machine that does no I/O and has no clock, so that
  every rule above is tested in virtual time. A small task runs it on a
  socket. The connection is always open and the state read every 9 s (5 while
  somebody looks), so a change never waits for a read. A dead connection costs
  a retry, not an error.
- **One thread, tasks, no locks**: tokio's current-thread runtime. Units are
  tasks that own their state and publish it; a request reads what is
  published, or sends the unit a wish and waits for its answer.
- **HTTP/1.1 and HTTP/2** (hyper) over TLS 1.3 (rustls with aws-lc-rs, which
  has X25519MLKEM768; its C and assembly are the one part that is not Rust).
  HTTP/2 matters: the event stream and every request share one connection, so
  the large post-quantum handshake is paid once.
- **Built for speed** (`opt-level = 3`) on Linux and Windows; the size-first
  builds return with the router ports.
- **Storage**: a new format. The first start imports 4.x's files and leaves
  them as they are, so going back to 4.x is installing it.
- **Web UI**: Dioxus, compiled to WebAssembly, a new design. **App**: Dioxus,
  everything 2.6.1 does, its concept kept. **CLI**: a new design.

## v3 logins

- **TLS 1.3 only**, X25519MLKEM768, a P-384 certificate. Breeze Core makes its
  own on first start, and the app pins it when pairing; your own certificate
  can be given instead. Plain HTTP is served to a reverse proxy on the same
  machine and to nobody else.
- **A device is two keys**, Ed25519 and ML-DSA-65. Both sign the SHA3-512 of
  the same message, and both must verify.
- **The server has the same two keys**, and proves itself with them in every
  login. The certificate alone would leave the server's side on one classical
  curve.
- **Signed once per login, and nothing is given up for it.** An ML-DSA-65
  signature is 3,309 bytes; on every request it would be most of the traffic.
  A login is a key exchange (X25519 and ML-KEM-768 together) that both sides
  sign: the session's secret is worked out by both and **never sent**. Every
  request then carries a counter and an HMAC-SHA3-512 over method, path,
  counter and body. A proxy that ends the TLS connection, or anybody else in
  between, sees all of it and can neither make a request nor change one, which
  is what a signature per request was for. Had the server simply handed out a
  secret, the proxy would have had it too.
  Checking a request costs 3 microseconds instead of 157.
- **Each request once.** The counter has a window of 128, so that requests may
  overtake each other; anything seen before, or older than that, is refused.
- **No clocks.** 4.x's signatures carry the time, and a phone with a wrong
  clock was once locked out by it. A counter needs none.
- **Pairing** exchanges the keys. Both sides turn everything they saw into
  the code the device shows, so somebody in between makes the codes differ,
  and a promise sent first keeps them from trying until they agree.

`crates/breeze-login` is all of it, for the server, the web UI, the app and
the CLI alike. `tests/reference.py` there is a second device, written from
this page in Python on OpenSSL's cryptography, which pairs with and logs in to
the real thing.

### The exact bytes

`H(what, fields...)` is SHA3-512 over `"Breeze Core v3"`, `what` and each
field, every one preceded by its length (8 bytes, little-endian).

| | |
|---|---|
| public | Ed25519 (32), ML-DSA-65 (1952) |
| id | the first 32 bytes of H("identity", public) |
| signature by `id` in `role` | Ed25519 (64) and ML-DSA-65 (3309, context `Breeze Core v3`), both of H("signature", role, id, what is signed) |
| offer | public, first 32 of H("promise", number) |
| answer | server public, server number (32) |
| code | 8 letters of `23456789ABCDEFGHJKLMNPQRSTUVWXYZ`, five bits each from the lowest of the first 8 bytes (little-endian) of H("code", device public, server public, number, server number) |
| hello | device id, random (32), X25519 (32), ML-KEM-768 key (1184) |
| reply | session (16), random (32), X25519 (32), ciphertext (1088); then the server's signature, role `server`, of T |
| T | H("login", server id, hello, reply without its signature) |
| finish | session (16), the device's signature, role `device`, of T |
| certificate | the server's signature, role `certificate`, of H("certificate", the certificate's SubjectPublicKeyInfo) |
| secret | first 32 of H("session", T, ML-KEM secret, X25519 secret) |
| `Authorization` | `Breeze3 <session>.<count>.<tag>`, hex; tag = first 32 of HMAC-SHA3-512(secret, "request", count (8, LE), method, path, body), each preceded by its length |

### Old logins

One setting, `BREEZE_LEGACY`:

| | an old login can |
|---|---|
| `upgrade` (default) | register v3 keys, once, and then it is gone. Nothing else |
| `allow` | do everything, as today. Said loudly at every start, in the web UI and in the app: move to v3 |
| `refuse` | do nothing |

30 days after v5 first started, `upgrade` becomes `refuse` by itself. A forged
old login could register keys while it lasts, so an upgrade replaces the old
device rather than adding one (the owner's phone then stops working, which
gets noticed), it is listed as such, and v1, a bare token, may do it from the
home network only.

## The app

`crates/breeze-app` is the app without a screen: servers, logins, the
connection, what was asked for and is not done yet, and every sentence that
is not simply a label. It gives a `Screen`, everything there is to show, and
takes an `Action`, what somebody did. So all of it is tested here, against
the real server, and nothing of it on a phone.

Around it, in the app's own repository, are the screens, in Jetpack Compose,
and a bridge of three calls in (`start`, `unlocked`, `act`) and two back
(`show`, `keep`), each of them bytes. Another platform needs those five and
its own screens.

- What there was last time is on disk, unencrypted and without any secret, so
  that `start` can return the first screen before the phone has unlocked
  anything. The logins are encrypted with a key that never leaves the phone.
- A change is on the screen at once and marked as under way. What the unit
  refuses goes back and is said.
- Nothing is listened to while nobody looks. A widget's button or a car is
  somebody who looks, for as long as it takes.
- A page that wants to know something once asks when it is opened, and it is
  forgotten when it is closed.

## Order

1. `breeze-unit` and `breeze-login`: done.
2. The store and its import; the server; v3; programs, timers, the stream:
   done. Asking Midea for a unit's key, and backups, still are not.
3. The web UI: done, but for that. `crates/breeze-web/build.sh` makes it, and
   the server is compiled with what that leaves in `dist/`.
4. The app: there, but for its release and a real phone. 5. The CLI. Then packages, then the other ports.

Tests against 4.4.0 stay the rule: the same requests to both, the same
answers, wherever v5 means to answer the same.
