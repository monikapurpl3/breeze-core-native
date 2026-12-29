# Installing from source

For a Linux or Windows machine without a package, or because you would rather
build it yourself. You get one program. (Other systems: 4.4.0, and
[how to build that](https://github.com/monikapurpl3/breeze-core-native/blob/v4.4.0/wiki/Installing-from-source.md).
The source packages for `rpmbuild`, `dpkg-buildpackage` and `makepkg` are 4.4.0's
as well, until 5.0.1.)

## What it takes

- **Rust**, a recent stable one, and **a C compiler**, for the TLS library.
- For the web page: the WebAssembly target, `wasm-bindgen`, `wasm-opt` and
  `brotli`. Without them you get a server that works and says it has no web page.

```sh
git clone https://github.com/monikapurpl3/breeze-core-native
cd breeze-core-native

rustup target add wasm32-unknown-unknown
crates/breeze-web/build.sh                      # says which wasm-bindgen it wants
cargo build --release -p breeze-core

sudo install -m 0755 target/release/breeze-core /usr/bin/breeze-core
```

One static file that runs on any Linux, the way the releases are built, takes
[Zig](https://ziglang.org) 0.16 and `cargo install cargo-zigbuild`:

```sh
cargo zigbuild --release -p breeze-core --target x86_64-unknown-linux-musl
```

## As a service

The files the packages install are in
[`packaging/nfpm`](https://github.com/monikapurpl3/breeze-core-native/tree/main/packaging/nfpm).
With systemd:

```sh
sudo useradd --system --no-create-home --shell /sbin/nologin breeze
sudo install -d -m 0750 -o breeze -g breeze /etc/breeze-core
sudo install -m 0640 -g breeze packaging/nfpm/breeze-core.env /etc/breeze-core/
sudo install -m 0644 packaging/nfpm/breeze-core.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now breeze-core
```

Any other way to start it needs three things: the settings from that file in its
environment, a user of its own, and a folder that user can write, in
`BREEZE_HOME` or at `/var/lib/breeze-core`. The command is `breeze-core serve`. It
stays in the foreground, writes its log to the terminal, and stops when it is
told to with `SIGTERM`.

Then: [First run and pairing](First-run-and-pairing).
