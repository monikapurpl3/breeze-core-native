# Breeze Core v5: design

A new codebase, not 4.x tidied up. 4.x's crates stay in this branch only as
the reference the new ones are tested against, and go when that is done.
Linux (the main distributions) and Windows first; every other port after
5.0.0. `main` stays 4.x.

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

Of 22 changes in a row, 20 took 741-758 ms, one 803 and one, where the unit
ignored a request, 2.2 s. A change that meets a routine read waits for it
first: at most one exchange, about one time in thirteen.

## Shape

- **`breeze-unit`** (exists): the wire format without allocation, and the
  connection as a state machine that does no I/O and has no clock, so that
  every rule above is tested in virtual time. A small task runs it on a
  socket. The connection is always open and the state read every 9 s (3 while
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
- **Signed once per session, not per request.** An ML-DSA-65 signature is
  3,309 bytes; on every request it would be most of the traffic. A login
  signs a challenge from the server, bound to the TLS connection where Breeze
  Core ends it itself, and gets a session secret. Requests carry a counter and
  an HMAC-SHA3-512 over method, path, counter and body.
- **No clocks.** 4.x's signatures carry the time, and a phone with a wrong
  clock was once locked out by it. A challenge and a counter need none.

### Old logins (to be decided)

The wish: v1 and v2 are allowed or they are not, by default not; and an old
profile on a client that knows v3 upgrades by itself. Those two meet in one
place: a server that refuses v2 outright has nobody to upgrade. Proposed:

| `BREEZE_LEGACY` | an old login can |
|---|---|
| `upgrade` (default) | register v3 keys, once, and then it is gone. Nothing else |
| `allow` | do everything, as today. Said loudly at every start, in the web UI and in the app: move to v3 |
| `refuse` | do nothing |

A forged old login could still register keys under `upgrade`. So it replaces
the old device rather than adding one (the owner's phone then stops working,
which gets noticed), it is listed in the web UI, and v1, a bare token, may do
it from the home network only. Open: whether `upgrade` turns into `refuse` by
itself after 30 days.

## Order

1. `breeze-unit`: done, but for what the units can do (capabilities) and
   discovery.
2. The store and its import; the server; v3; programs, timers, the stream.
3. The web UI. 4. The app. 5. The CLI. Then packages, then the other ports.

Tests against 4.4.0 stay the rule: the same requests to both, the same
answers, wherever v5 means to answer the same.
