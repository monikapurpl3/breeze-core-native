# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

**Breeze Core v5**: a server for Midea air conditioners that needs nobody's
cloud, with a web UI, a command line, and everything the
[Breeze app](https://github.com/monikapurpl3/breeze) is made of except its
screens. Rust throughout; the web UI is Dioxus, compiled to WebAssembly.

It is a new codebase, not 4.x tidied up. Two documents come before this one:

- [DESIGN-v5.md](DESIGN-v5.md): what it is for, how it is built and why, the
  v3 login down to its bytes.
- [FINDINGS-v5.md](FINDINGS-v5.md): everything that was measured. **Add to it**
  whenever something is measured or a surprise explains itself. No room names,
  hosts or addresses in it: this repository is public.

**Ports.** 5.0.0 is for Linux and Windows, on x86 and ARM. Everything else
4.4.0 ran on (macOS, the BSDs, OPNsense, OpenWrt, Termux, RISC-V, POWER, ...)
stays at 4.4.0 until 5.0.1. Do not build those for a 5.0.x before then. 4.x's
code is at the tag `v4.4.0`.

## The crates

| crate | is |
|---|---|
| `breeze-unit` | one air conditioner: wire format, connection (a state machine without I/O or a clock), the task that runs it, discovery |
| `breeze-login` | v3 logins for both ends: keys, pairing, sessions. No I/O, no clock |
| `breeze-api` | what server and clients say to each other: shapes, and the rules they keep |
| `breeze-core` | the server and the command line (`src/cli/`); the package that is released |
| `breeze-client` | a client: pairing, logging in, asking, listening. Native and in a browser |
| `breeze-midea` | the one thing only Midea can give: a unit's token and key |
| `breeze-words` | every sentence a person reads, in seven languages |
| `breeze-web` | the web UI |
| `breeze-app` | the Android app without its screens: `Action` in, `Screen` out |
| `breeze-proto` | 4.x's protocol code, **for tests only**: the outside opinion on `breeze-unit`, and what the pretend unit in the tests speaks |

The server is one thread (tokio, current-thread) and has no locks: units,
connections and timers are tasks. Never block in it, and never hold a
`RefCell` borrow across an `.await`.

## Commands

```bash
crates/breeze-web/build.sh          # the web UI, into dist/: BEFORE the server, which contains it
cargo nextest run --workspace       # or cargo test; no hardware, no network
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p breeze-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --all --check

# A server of your own, nowhere near an installed one
BREEZE_HOME=./v5 BREEZE_FROM=./v4 BREEZE_PORT=8421 cargo run -p breeze-core -- serve
```

`dist/` is not in git. A server built without it works and says it has no web
UI. The words of the app are generated from `breeze-words`:
`cargo run -p breeze-words --example android -- <the app's res folder>`.

**Never** point a test server at somebody's real household, and bind tests to
127.0.0.1. `breeze-core pair` and every scan look at the real network.
`packaging/test/verify-household.sh` does all of that in containers, with units
by [breeze-mock](https://github.com/monikapurpl3/breeze-mock).

## The rule that has caught every real bug

**Verify against something external, never against your own fixtures.** A test
written from the same reading as the code tests the reading. What has caught
things so far: 4.x's independent protocol code, OpenSSL and argon2 in Python
for the cryptography (`breeze-login/tests/reference.py`), a real 4.4.0 with a
real household folder, the real packages of the last release, a real systemd,
a real Windows service, a browser, an emulator with the last released app, and
real units. The same evening's examples: an upgraded Windows service still
named 4.x's folder in 4.x's way and would have started empty; the wizard set
up proxies the app cannot use; a closed pipe crashed the command line.

## What must not change by accident

**The wire is what 4.x's was**, wherever a client can see it:

- An `id` is a **string**: 48 bits, and clients put it in addresses.
- Modes and fan speeds go by name (`"COOL"`). What is not known is
  `"UNKNOWN"`, never the first of the list.
- `GET /api/units/state` is `{"states": [...], "errors": [...]}`: one unit that
  is unplugged does not spoil the others.
- The reason codes and `retryable` in a refusal. They exist because a phone
  with a wrong clock once could not be told from one that was put out, and the
  app threw its key away.
- `features` says what this server can do, not what it is meant to.
- No CORS header, ever: the page comes from the same server, and any other page
  in the house must not get to drive this.

**Two formats are frozen**, each with a known answer in a test that something
else worked out first: v3's messages (DESIGN-v5.md has the bytes) and the
backup file (`cli/backup.rs`; format 1, which 4.4.0 wrote too and which is
opened for ever). If such a test fails, the change is wrong, not the test.

**4.x's folder is read once and never written.** Installing 4.4.0 again is all
it takes to go back, and that has to stay true.

**Logins.** The old ones (v1, v2) are `legacy.rs` and the switch
`BREEZE_LEGACY`; the default lets them move to v3 for 30 days and do nothing
else. Never make them do more by default. A nonce or a counter is spent only
after the signature was good. Only a proxy on this same machine is believed
about who is asking.

**A unit** answers one request at a time, in about 718 ms, is deaf for half a
second after the handshake, and hangs up after 30 s of silence. Everything in
`breeze-unit` that waits does so because of a line in DESIGN-v5.md's table; do
not add a wait without a measurement.

**Secrets.** A Midea password is used for one login and dropped (`Zeroizing`).
A unit's token and key never leave by the API, only whether there are any.
Never test `fetch` with somebody's real account.

## The web UI and the app

- The look: `static/breeze.css`; everything's colour comes from `--seed`.
- Every control is a real one (`<button>`, `<input>`), with a name and a state,
  reachable by keyboard and said by a screen reader. Check with the browser's
  accessibility tree, not by looking.
- No sentence outside `breeze-words`. A message that lacks a language does not
  build. Arguments are in the alphabetical order of their names.
- What the household was is shown at once, and what it is a moment later.

## Style

Short modules, each with a paragraph on top that says what it is for. Comments
say why, not what. Names are ordinary words. Messages to a person say what
happened and what to do about it, without jargon, and never blame them.

## Release machinery: not in this repository

The scripts that build, sign, verify and publish the packages, and the setup
of the host that serves them, are kept out of this public repository. They
live in this working tree, tracked by a local-only repository
(`M:\breeze-release.git`; `git rel status`, `git rel commit`), with their
notes in `release/PRIVATE.md`: read that before any packaging or release work.
A local pre-commit hook refuses to commit them here; never `git add -f` them,
and never `git clean -x` this tree, which would delete them.

What stays public is everything that ends up on a user's machine (service
files, package install scripts and recipes, the OPNsense plugin, the Windows
installer, the Dockerfiles, `site/migrate.sh`), plus `build-binaries.sh`, and
`packaging/windows/wingup/` in full: WinGUp is GPL-3.0, so its patch and build
script are the corresponding source for the updater the installer ships.
