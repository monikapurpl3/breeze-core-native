# Contributing to Breeze Core

Patches, device reports and documentation fixes are all welcome. It is a hobby
project, so replies may take a few days.

## Building it

It takes a stable Rust and a C compiler. The web UI is part of the program and
is built first; that takes the WebAssembly target, `wasm-bindgen`, `wasm-opt`
and `brotli` (`build.sh` says which version it wants):

```sh
crates/breeze-web/build.sh
cargo build --release -p breeze-core
```

Without the first step everything works, and the server says it has no web UI.

To try it without going near an installed one:

```sh
BREEZE_HOME=/tmp/v5 BREEZE_FROM=/tmp/none BREEZE_PORT=8421 cargo run -p breeze-core -- serve
```

[breeze-mock](https://github.com/monikapurpl3/breeze-mock) pretends to be air
conditioners, if you have none to spare.

## Before you open a pull request

CI runs these, with the stable toolchain:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p breeze-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --all --check
```

None of the tests needs an air conditioner or a network. They run the real
server against a pretend unit that speaks the real protocol.

## What to know first

[DESIGN-v5.md](DESIGN-v5.md) says what this is for and why it is built the way it
is. [CLAUDE.md](CLAUDE.md) has the rules in short, for people as much as for the
machine it is named after. The ones that surprise most:

- **The wire is shared** by the server, the web UI, the app, the command line
  and whatever people have scripted. Add to it freely, and change it only for a
  reason that is worth breaking them. A unit's id is a string, and a mode is a
  name.
- **Check against something that is not yours.** A test written from the same
  reading as the code only tests the reading. There is 4.x's protocol code, a
  second implementation of the logins in Python, and there are the last
  release's own packages.
- **One thread.** Never block in the server.
- **Every sentence a person reads** is in `crates/breeze-words`, in seven
  languages. If you do not speak one, say so in the pull request; do not leave it
  out, because then it does not build.
- **Comments say why, not what.**

## A unit that misbehaves

`breeze-core diag --nerd` writes down everything that helps, without a secret in
it. Attach that, and say which model it is.

## Security

Please report vulnerabilities privately — see [SECURITY.md](SECURITY.md), not a
public issue.

## Licence

By contributing you agree your work is licensed under AGPL-3.0-or-later, the
same as the project.
