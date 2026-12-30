# Version history

What each release gave you, newest first. Downloads are on the
[releases page](https://github.com/monikapurpl3/breeze-core-native/releases)
and, for every package manager, on
[aspic](https://aspic.salataputarica.hr.eu.org).

| | | |
|---|---|---|
| **5.0.0** | 30 Dec 2026 | a new program: post-quantum encryption and logins, a new web UI, taps that take 0.75 s, a command line that works from anywhere. Linux and Windows first. [Upgrading to 5](Upgrading-to-5) |
| **4.4.0** | 15 Nov 2026 | a CSV log of every unit's state; encrypted backup and restore; `sudo pair` no longer leaves a service that cannot start; NetBSD's service stays up after a reboot; a rustls security fix; `diag --nerd` from any directory |
| **4.3.2** | 4 Oct 2026 | a web panel usable without a mouse or without sight; `control` says when a unit refuses. **13 Oct:** the same release for more machines — 32-bit x86, ARMv6 (every Raspberry Pi), LoongArch, big-endian POWER and Cavium Octeon, with no code change. **24 Oct:** OPNsense plugin `4.3.2_1`, the Devices tab working on PHP 8.5 in a development deployment |
| **4.3.1** | 3 Oct 2026 | macOS; a Homebrew tap for macOS and Linux; the panel's header on phones |
| **4.3.0** | 2 Oct 2026 | Termux, MIPS, OpenWrt 25.12, source packages; `fetch`, `proxy`, `diag --nerd`; the X-Forwarded-For fix |
| **4.2.0** | 27 Sep 2026 | scheduled starts; a self-updating Windows installer; OPNsense survives a reboot |
| **4.1.1** | 24 Sep 2026 | a unit's refusals made visible, as `not_applied` |
| **4.1.0** | 23 Sep 2026 | responsiveness: taps no longer queue behind a unit, connections kept warm |
| **4.0.2** | 9 Sep 2026 | three settings back from constants; Void and Gentoo; two CLI fixes |
| **4.0.1** | 8 Sep 2026 | the differences from 3.2.0, from 142 to none undocumented |
| **4.0.0** | 24 Aug 2026 | the Rust reimplementation: one static binary, installed over 3.x |

---

**4.x** was the first version in Rust, and is what every system besides Linux and
Windows has until 5.0.1.

**3.x and earlier** are the Python implementation that 4.0.0 replaced.
Everything published for it stays where it is and keeps installing, and the
details are in [its own version history](https://github.com/monikapurpl3/breeze-core/wiki/Version-history).

| | | |
|---|---|---|
| **3.2.0** | 21 Aug 2026 | one-shot timers, the panel signs its requests, OPNsense, containers rebuilt |
| **3.1.0** | 18 Aug 2026 | live web panel (SSE), programs and Nerd in the browser |
| **3.0.5** | 16 Aug 2026 | `GET /api/system` — the whole deployment, introspected |
| **3.0.2** | 13 Aug 2026 | the lockout postmortem: auth logging, 401 reason codes, fail2ban fixes |
| **3.0.1** | 23 Jul 2026 | first stable 3.0; FreeBSD and NetBSD packages |
| **3.0.0** | 21–22 Jul 2026 | Ed25519 request signing, SSE push, scan-to-add, capabilities, metrics |
| **2.6.1** | 10 Jul 2026 | SELinux label fix — writes silently denied on RHEL-family |
| **2.6.0** | 10 Jul 2026 | `diag` / `approve` / `devices` / `revoke` built into the binary |
| **2.5.0** | 10 Jul 2026 | no Python needed: self-contained native packages for 15+ distros |
| **2.4.3** | 7 Jul 2026 | `config.json` 640, so the admin CLIs work without `sudo` |
| **2.4.2** | 7 Jul 2026 | web panel refresh, six colour palettes, build-info footer |
| **2.4.1** | 6 Jul 2026 | web panel brought back to parity with the app |
| **2.4.0** | 6 Jul 2026 | batch state, `/version`, `/health`, delete-unit, brotli |
| **2.3.0** | 5 Jul 2026 | first-class Windows: installer, service, Caddy wizard |
| **2.2.1** | 5 Jul 2026 | non-systemd inits and musl hosts |
| **2.2.0** | 5 Jul 2026 | authenticated config API — rename and add units remotely |
| **1.0.0** | 4 Jul 2026 | the first working thing |

---

## 4.3.2 — 4 October 2026

A web panel that works with a keyboard alone, a screen reader, switch access
and voice control, and a command line that says when a unit refuses.

**Fixed**

- **The web panel can be used without a mouse, and without seeing it.**
  Power, eco, turbo and the two flaps were unnamed shapes that a keyboard
  could not reach and a screen reader could not see, so a blind user could not
  switch a unit on. The mode and fan buttons showed which was chosen only by
  colour. Now:
  - every control is a real button that says what it is and whether it is
    on, and Tab and Enter or Space reach and work all of them;
  - changes are spoken without moving focus: the target temperature, a unit
    refusing a change or going offline, and the pairing code, letter by
    letter;
  - every window (pairing, adding a unit, Programs, Nerd, timers) is a
    proper dialog that Escape closes;
  - the page can be zoomed, focus always shows, the targets are bigger, and
    the system's "reduce motion" is respected.

  See [The web panel](https://github.com/monikapurpl3/breeze-core-native/blob/v4.4.0/wiki/The-web-panel.md#accessibility).
- **`breeze-core control` says when a unit refuses a change.** A unit
  answers either way, so a setting it did not accept (eco while heating, on
  many units) looked like success. It now prints what was refused and why,
  as the panel does. For a unit that is off, the answer also says what it is
  set to, so a temperature changed while it is off is confirmed. See
  [Command-line tools](Command-line-tools).

**Changed**

- **The Android app is on aspic too,** at
  [/breeze/](https://aspic.salataputarica.hr.eu.org/breeze/). Its current
  release, Breeze 2.3.1, brings the same accessibility work to the app.
  bolero, which had the app before, stays at 2.2.7 and says so.

## 4.3.1 — 3 October 2026

Breeze Core on a Mac, Homebrew on both macOS and Linux, and a web panel
header that fits a phone.

**New**

- **macOS**, Apple silicon and Intel, macOS 13 or newer. The binaries are
  cross-built on the same machine as every Linux one, and run on real Macs in
  CI each time anything they are built from changes. See
  [Ports and architectures](Ports-and-architectures#macos).
- **A Homebrew tap on aspic**, one formula for macOS and for Homebrew on
  Linux:

  ```sh
  brew tap aspic/breeze https://aspic.salataputarica.hr.eu.org/homebrew/breeze.git
  brew trust aspic/breeze
  brew install breeze-core
  brew services start breeze-core
  ```

  It keeps its files in `$(brew --prefix)/etc/breeze-core`, reads the same
  `breeze-core.env` as the Linux packages, and `brew upgrade` brings each
  release. CI installs it on both kinds of Mac and on x86-64 and ARM64 Linux.
  See [Installing with Homebrew](Installing-with-Homebrew).

**Fixed**

- **The web panel's header fits a phone.** Its six buttons (Theme, °C, the
  chirp toggle, Programs, Nerd, Add unit) sat in one row that never wrapped.
  On a phone, and on a tablet in portrait, they ran off the right edge of the
  screen. They now wrap: on a phone they take rows of their own under the
  title, and the Theme popover opens rightward, so it stays on screen. Wide
  screens look as before.

**Changed**

- **`breeze-core fetch` no longer prints your Midea email or phone number.**
  Two messages repeated it back. That output is what people paste into bug
  reports, so it now says "that account" or "the same email or phone number".
  The password prompt still names the account; it goes to the terminal, not to
  the output.

**For contributors**

- The Python parity tools are gone (`tools/`, `packaging/test/differential.py`,
  the fixture generators), now that the Python line is frozen at 3.2.0 and they
  had nothing left to compare. The fixtures they made stay. Two device-probe
  examples that had served their purpose are gone too.
- Every script in the repository is executable in git, so
  `./packaging/build-binaries.sh` works on a Linux checkout.

## 4.3.0 — 2 October 2026

Four new places to run it: Termux, MIPS routers, OpenWrt 25.12's new package
manager, and source packages you build yourself. And three new commands: one
that gets a V3 unit's token from your Midea account, one that sets up a
reverse proxy for you, and one that turns `diag` into a file for a bug report.
**Plus a security fix for anyone running behind a reverse proxy, Apache above
all. Upgrade if you are.**

**Security**

- **Behind a reverse proxy, the server now trusts the *right-most*
  `X-Forwarded-For` entry**, the one the proxy itself added. It used to take
  the left-most. The wiki's Apache configuration until October 2026 *appended*
  to the client's header rather than replacing it. Behind it, a request sent
  with `X-Forwarded-For: 192.168.1.5` passed the LAN-only check from anywhere,
  and could approve its own pairing. nginx with `$remote_addr` and Caddy were
  never affected. 4.3.0 is safe behind the old Apache configuration too, but
  change the configuration anyway: see
  [Reverse proxy and TLS](Reverse-proxy-and-TLS#apache).
- **The access log names the real client behind a proxy**, as
  `203.0.113.9 (via 127.0.0.1)`. It used to read `127.0.0.1` for every
  request.

**New commands**

- **`breeze-core fetch`** gets a V3 unit's token and key from the account the
  unit is paired with, on MSmartHome or Meiju. It checks each one on the unit
  before saving it. It asks which cloud knows your account before any password
  is sent, and the password is never stored. **NetHome Plus has refused every
  token since August 2026**, so for units that came with it, `fetch` explains
  how to move them to MSmartHome, and which units to leave alone. The panel's
  *add unit* form uses the same clouds. See
  [Command-line tools](Command-line-tools#pair-and-fetch).
- **`breeze-core proxy`** puts nginx, Apache or Caddy in front, with the DNS
  record explained and checked, a Let's Encrypt certificate, and Breeze Core
  moved behind it. It asks before every step. It has `--dry-run`, and
  `--undo` takes every change back out. On Linux; on Windows it opens the
  installer's Caddy wizard. See
  [Reverse proxy and TLS](Reverse-proxy-and-TLS#or-let-breeze-core-proxy-do-it).
- **`breeze-core diag --nerd [FILE]`** writes every check, `/api/system` and
  the version to one JSON file, with no keys or tokens in it, for attaching to
  a bug report.

**New ports**

- **Termux**, on aarch64, arm and x86_64 Android: a real Android build with
  termux-services, from its own signed apt repository. See
  [Installing on Termux](Installing-on-Termux).
- **MIPS OpenWrt routers** (`mipsel_24kc` and `mips_24kc`), static, in both
  OpenWrt feeds.
- **An apk v3 feed for OpenWrt 25.12**, alongside the opkg feed for 24.10.
- **The OpenWrt packages work at last.** OpenWrt has no `addgroup`,
  `adduser` or `getent`, so every OpenWrt package before this one failed to
  create its `breeze` account, and procd could not start the service. They
  now use OpenWrt's own `/lib/functions.sh`, and are tested installing,
  serving and removing on 24.10 and 25.12.
- **Source packages**: an SRPM, a Debian source package and an Arch source
  tarball. You can get them through `dnf download --source`, `apt source` or
  aspic, and build them offline with `rpmbuild`, `dpkg-buildpackage` or
  `makepkg`. See [Installing from source](Installing-from-source).

**Fixed**

- **Removing the package on Arch or Alpine stopped nothing.** The service
  stayed enabled, running a deleted binary. pacman and apk pass the old
  version to the remove script, which only recognised `remove` and `0`.
- **The `.tar.zst` downloads hold a `breeze-core` you can run.** Every one
  before this stored it without the execute bit, so it needed a `chmod +x`
  after unpacking. Packages were never affected.

## 4.2.0 — 27 September 2026

Timers switch a unit **on** as well as off: "on in 3 days at 07:30", beside
"off in 45 minutes". And the web panel sets both at last; until now only the
app could. On Windows, a new installer that keeps itself up to date.

**What changed**

- **A scheduled start.** `POST /api/timers` takes `{"days": 3, "at": "07:30"}`:
  on, on the server's date plus `days`, at that time on the server's clock, up
  to 30 days ahead. It only switches the unit on, in the mode and at the
  temperature it last had. A time already gone today is refused, and says so.
  Advertised as the `timer_at` feature. See [Timers](Timers).
- **One of each per unit.** A new start replaces the unit's start, a new sleep
  timer its sleep timer, and neither touches the other. Every timer says which
  it is in `kind`.
- **`GET /api/timers` lists only sleep timers** unless it asks for
  `?kind=all`. An app from before this would have shown a start three days out
  as "switching off in 53 h".
- **A start the server was down for is dropped, not fired late.** More than 15
  minutes past its moment, it is removed with a line in the log, so "on at
  07:30" does not become "on at 14:00" in an empty house. A late sleep timer
  still fires, as before.
- **The web panel**: a timer button on every unit card, a dialog with both
  halves, and a chip for each pending timer with its own cancel.
- **The Breeze app, 2.3.0**, has the start in its timer sheet.
- `timers.json` from 4.1 reads and writes unchanged. Only a start is stored
  with a `kind`.
- **The Windows installer asks Simple or Advanced**, and on an upgrade whether
  to keep the settings or review them. It **downloads NSSM** during setup,
  checked against pinned hashes, instead of carrying it — antivirus products
  flag installers that embed NSSM — so an offline machine needs the zip put
  beside it. And it **checks for updates** (WinGUp, LGPL-3.0), trusting only
  HTTPS to aspic; there is a Check for updates shortcut, and a check at sign-in
  that can be turned off. See [Installing on Windows](Installing-on-Windows).
- **The OPNsense plugin survives a reboot.** Up to 4.1.1 it ran until the
  firewall rebooted and then could not start, twice over: it wrote its enable
  setting to `/usr/local/etc/rc.conf.d`, which OPNsense's boot does not read,
  and its service account was uid 8420 — and OPNsense deletes every account
  from 2000 up that it does not manage, at each boot. The setting is in
  `/etc/rc.conf.d` now and the account is 1842, moved over on upgrade; tested
  by rebooting. Upgrade with `pkg add -f` — plain `pkg add` refuses while any
  version is installed.
- **The OPNsense plugin** also installs on 26.7 as well as 26.1, its Save
  saves, the service survives an upgrade, and it has Units, Devices and
  environment tabs. These went out on 26 September as a republished 4.1.1
  plugin; 4.2.0 is the first release that carries them. See
  [Installing on OPNsense](Installing-on-OPNsense).
- **`migrate.sh` asks aspic which release is current** instead of carrying a
  version. It carried 4.0.0 until now, so the backup's manifest named the wrong
  target, the last check warned "expected 4.0.0", and on NetBSD and OpenBSD —
  which install by filename — it fetched a package aspic no longer had. Its
  checksums change this once, and are updated in
  [Upgrading to 4.x](Upgrading-to-4#hashes-of-migratesh).
- aspic's project page lists every package tree, with its key and downloads.

## 4.1.1 — 24 September 2026

The air conditioner's refusals are visible. A unit that ignores part of a
command still answers it, with its state unchanged, so a refused change looked
like the control springing back — and was easy to take for a bug.

**Flaps were not broken in 4.1.0.** They were reported as broken the week the
weather turned, and it was the units: when one starts heating it holds its
louvres still until warm air is coming out, and ignores flap changes until
then. 4.0.2 and msmart — the library the Python version used — were refused in
exactly the same way, and after five minutes of heating the same command
worked. Measured one flap change at a time, straight after switching into each
mode:

| | Do the flaps change? |
|---|---|
| switched off, any mode | no |
| fan, dry, cool, auto | yes, at once |
| heating, just switched on or into heating | no — held still |
| heating, once warm air is coming out | yes |

**What changed**

- **The control reply says what the unit refused**, as `not_applied`: the
  fields of that request the unit did not take. Compared against what was
  actually sent, so a tap overtaken by a later one is not counted as refused.
  Always present, additive, advertised as `control_feedback` — the first feature
  the Python version never had.
- **The web panel says so, in words**, under the card and in amber rather than
  red, since it is not an error: *"The air conditioner didn't accept the flap
  change — the unit refused it, not Breeze Core"*, followed by why — switched
  off; warming up to heat, try again shortly; eco only while cooling.
- **The Breeze app, 2.2.9**, shows the same message.
- A new [Troubleshooting](Troubleshooting) entry covers all of it.
- Release tooling: the GitHub release assets are assembled by script, from the
  signed repository tree.

## 4.1.0 — 23 September 2026

Responsiveness. Tapping + or − repeatedly no longer queues up behind the unit,
a request a unit ignores is asked again in two seconds rather than ten, and
opening the app again no longer waits for a reconnect.

**Why 4.0.2 felt slower than 3.2.0**, from two days of a real server's request
log and a probe watching a unit's connection packet by packet:

- **every control was two round-trips** — read the unit, then write it —
  1.47 s where 3.2.0 took one;
- **controls to a busy unit ran one after another**, each holding a server
  thread while it waited. Ten taps finished 32 s after the tapping stopped,
  each answered with a temperature already tapped past, and the other units
  and even the plain unit list (11.7 s) waited behind them;
- **a request the unit ignored cost 12.5 s**: a ten-second timeout, then a
  reconnect. Units do ignore the odd request — about one in thirty — while the
  connection itself stays perfectly usable.

**What changed**

- **Controls merge.** One that arrives while the unit is busy folds into the
  next command, which carries every change and answers all of them.
- **One round-trip per control**, built on what the unit reported in the last
  ten seconds; the unit is read first only when nothing that recent is on hand.
- **Reads share.** A read that waited behind another read or a control takes
  its answer, so opening the app — a batch read and the live stream at once —
  reads each unit once, not twice.
- **Nothing that only needs a name waits on a unit**: `GET /api/units` and the
  Nerd panel read copies kept beside each unit.
- **An ignored request is resent after 2 s on the same connection.** A reply
  that turns up late after all is discarded rather than taken as the answer to
  the next command, and a connection the unit has closed is noticed before a
  request is written into it.
- **Keeping connections warm**, `BREEZE_KEEP_WARM`: for 30 minutes after the
  server was last used, each quiet unit is read every 20–25 s so its
  connection outlives the unit's 30-second idle timer. Any duration, `off`, or
  `always`. See [Configuration](https://github.com/monikapurpl3/breeze-core-native/blob/v4.4.0/wiki/Configuration.md#keeping-connections-warm).
- **The Nerd panel** shows `keep_warm`, whether it is active right now, and for
  each unit a `link` block — connections opened, requests resent, stale replies
  discarded. A unit with a weak signal shows up there first.

Measured on a real unit, same server and network:

| | 4.0.2 | 4.1.0 |
|---|---|---|
| ten taps 0.25 s apart: last reply | 32 s after the tapping stopped | **1.5 s** after the last tap |
| commands sent for those ten taps | 10, two round-trips each | **5, one round-trip each** |
| `GET /api/units` while a unit is busy | up to 11.7 s | **2 ms** |
| a read after 45 s idle | ~1.8 s, reconnecting | **0.73 s** |

**Windows installer**

Installing over an existing copy **upgrades it in place**. Before, it
re-registered the service from defaults — back to the LAN address and port
8420, `--behind-proxy` dropped, the environment replaced (anything added with
`nssm edit`, `BREEZE_WORKERS` included) and the inbound LAN firewall rule
reopened on a machine set up proxy-only. Now it stops the service, replaces the
files, changes only which executable the service runs, and starts it again if
it was running. It also finds a previous install directory again — it had
been looking in the 32-bit registry view, where it never writes — and a service
left over from the Python line is still configured from scratch, as it has to
be.

**The Breeze app, 2.2.8**, pairs with this: it shows only the newest tap's
reply, reverts a failed control to what the server last reported rather than
to "before this tap", and does not let a push or poll overwrite a unit while a
control for it is in flight. With both, the temperature no longer walks back
through values already tapped past.

## 4.0.2 — 9 September 2026

Settings that had quietly become constants are settings again, two new package
managers, and two CLI papercuts.

**Configuration**

Three values were compile-time constants in 4.0.0 and are read from the
environment again. One default changed:

| | | |
|---|---|---|
| `AC_CODE_TTL` | `60` | seconds a pairing code lives |
| `AC_TOKEN_TTL_DAYS` | **`3650`** | days a device credential lives — was 90 |
| `AC_AUTH_SKEW_SECONDS` | `60` | signed-request clock skew, each way |

Ten years rather than ninety days because the failure mode of a short lifetime
is a phone that stops working while its owner is away from the LAN that could
re-approve it. `0` or less means never.

Fixing them had been justified as removing "a switch whose only use was a worse
configuration". For the credential lifetime that was simply wrong — on a LAN
deployment the alternative to a long life is re-pairing every phone in the
house on a timer — and removing the setting silently *shortened* it for anyone
who had set it.

`GET /api/system` reports the live values now rather than the constants, and
both worker settings are clamped where they are read, so a `BREEZE_WORKERS=0`
is reported as the `1` the server is actually running.

**New**

- **Void Linux and Gentoo packages.** Ten `.xbps` — five architectures ×
  glibc and musl — in a signed repository, and a Gentoo overlay with
  `app-misc/breeze-core-bin`. See
  [Ports and architectures](Ports-and-architectures).
- **`BREEZE_BG_WORKERS`**, how many units the background state poller contacts
  at once. Default `1`, which is the previous behaviour exactly. Raise it when
  a poll pass stops fitting inside `AC_STREAM_TICK` — at roughly a second per
  unit, more than about five means every tick starts later than the last. It is
  *not* a count of background threads: the timer runner, the scheduler and the
  poller are one thread each because each is a singleton role, and a second
  scheduler would fire every program twice. See
  [Configuration](Configuration).
- **Init templates for runit, s6, SysV, supervisord and launchd**, in
  `deploy/init/`, alongside the systemd, OpenRC, procd and BSD rc scripts the
  packages already install.

**Fixed**

- **`breeze-core` with no arguments started a server.** It prints the usage
  now, which is what the reference did. The old default was justified by "an
  init script may simply exec the binary" — nothing does; all eleven init
  scripts here pass `serve` explicitly. The cost was paid by people instead: a
  curious `breeze-core` at a shell either collided with the running server
  ("Address in use") or failed to read a config it has no permission for
  ("Permission denied"), and since neither message mentions serving, the binary
  looked like it needed root to print its own help.
- **A store error did not say which file.** `Permission denied (os error 13)`
  and nothing else — no path, no indication that a file was even involved.
  Every store error names its path now, and a permission failure adds that the
  stores belong to the service account.
- **The legacy-config hint printed as one long line**, with thirty-space gaps
  in the middle of it, from a multi-line string literal that carried its own
  source indentation.
- **The usage text** was a wall of prose in a single paragraph. Three short
  groups now.

## 4.0.1 — 8 September 2026

A bug-fix release, and most of what it fixes was found by a tool rather than by
reading code.

`packaging/test/differential.py` runs 4.x and a live 3.2.0 against the *same*
`config.json` and diffs every endpoint — status code, JSON type, shape, value.
It started at **142 differences** and ends at none that are not documented with
a reason. That check exists because a unit test agrees with whatever the code
does, so it cannot catch a misunderstanding of the contract; the reference is
still installable, so the honest test is to ask both and compare.

**Fixed**

- **A bad enum answered `422`; the reference answers `400`.** The split is
  inherited rather than designed — pydantic rejected numeric bounds while
  parsing, so FastAPI produced its own `422`, while an unknown mode name
  survived parsing and was refused with an explicit `400`. Answering one status
  for everything is invisible until a client branches on it.
- **The bad-enum message wording**, back to the reference's `Unknown mode: X`.
- **`/api/system` reported a null init system on a hardened deployment.** It read
  `/proc/1/comm` and nothing else, which `ProtectProc=invisible` makes
  unreadable — and that directive is in the project's own hardening drop-in. It
  also meant a null init on macOS, Windows and all three BSDs, which have no
  `/proc` at all. Now checks `/run/systemd/system` first, as the reference does,
  plus OpenRC, procd, runit and s6 markers, with pid 1 kept as the last resort
  for the container case where the server itself *is* pid 1.
- **Six `settings.*` fields were missing from `/api/system`** — the ones 4.0.0
  turned into constants. "No longer configurable" is not "no longer a fact": the
  panel displays them by name and showed blanks. Reported with their fixed
  values.
- **`os.*` used our own field names** where the reference has established ones,
  so `distro_id`, `distro_version`, `pretty_name`, `system`, `hostname`,
  `kernel_version` and `libc` all read blank in the panel.
- **Also added to `/api/system`:** `network.bind_host` / `bind_port`,
  `cpu.cores` / `arch` / `endianness`, `paths.package`, `server.installed_at`,
  and per-unit `online` and cached `capabilities`.
- **`capabilities` sent `30.0` where the reference sends `30`.** JSON has one
  number type and consumers do not: invisible to JavaScript, fatal to a client
  that asks for an integer.
- **`b64_decode` accepted url-safe base64 only; the reference accepts both.**
  Python's `urlsafe_b64decode` leaves an already-present `+` or `/` valid, so
  standard base64 has always worked against 3.x. Refusing it broke such clients
  *intermittently* — a signature encodes without a `+` or `/` roughly 7% of the
  time, so about one request in fourteen succeeded, which is far worse than
  failing outright. Neither the web panel nor the Android app was affected; both
  already emit base64url.

**Added**

- **An access log, on by default.** One line per request: peer, method, path,
  status, duration. 4.0.0 logged a single line per process lifetime, so a
  misbehaving deployment left nothing to look at. `BREEZE_LOG=0` silences it.
- **`BREEZE_DEBUG=1`** traces the control path — the JSON a client sent, what the
  unit reported before the merge, the setpoint sent to it, what the unit echoed
  back — and dumps the exact canonical string behind any rejected signature.
- **A reference byte vector for the control frame.** `get_state` was pinned to
  msmart-ng's real bytes from the start; `set_state`, the frame that actually
  changes a unit, had none.
- **Container images** — see below.

**Not in the 4.0.1 release**

No FreeBSD, NetBSD, OpenBSD or OPNsense packages: those are built on real
machines and the build hosts were unreachable. They will be added to the 4.0.1
release rather than held for the next one.

### Containers, new in 4.0.1

Two images replacing the Python line's five:

| Tag | Base | On disk |
|---|---|---|
| `4.0.1` | `scratch` | **4.3 MB** |
| `4.0.1-debug` | `busybox:musl` | 5.9 MB |

Against 137 MB for the Alpine image and 291 MB for UBI. All five of the old ones
existed because an interpreter needs a distribution around it, and that reason is
gone. amd64 and arm64. Details: [Installing with containers](Installing-with-containers).

## 4.0.0 — 24 August 2026

The Rust reimplementation. Same REST API, same store files, same `AC_*`
variables, same service name, same panel, same Android app — meant to be
installed *over* a 3.x deployment rather than migrated to.

| | 3.2.0 | 4.0.0 |
|---|---|---|
| what installs | interpreter + ~40 wheels, or a ~25 MB frozen bundle | one ~2.5 MB executable |
| package dependencies | `python312` / `python311` and friends | **none** |
| resident memory | ~62 MB | **~2.4 MB** |
| disk installed | ~59 MB | **~3 MB** |
| architectures with packages | amd64, arm64, armhf | those **plus riscv64, ppc64le, s390x** |
| OpenBSD | source install into a virtualenv | a signed `pkg_add` package |
| build | emulate the target, compile on it | cross-compile, no emulation |

Those memory and disk figures are measured on one x86-64 server with the same
three units paired, before and after the in-place upgrade.

**What changed underneath**

- **The Midea LAN protocol is implemented directly.** No
  [msmart-ng](https://github.com/mill1000/midea-msmart), no Python: V2/V3
  framing, the handshake, the encryption and discovery all live in
  `breeze-proto`, pinned against the reference implementation's own byte vectors.
- **The panel is compiled in.** A build script generates an `include_bytes!`
  table from `static/`, so there is no directory to deploy and no
  `WorkingDirectory` to get wrong.
- **`breeze-store` reads and writes 3.x's files byte-for-byte**, including
  fields it does not use and `null` for an absent optional rather than omitting
  the key. That is what makes the upgrade an upgrade.
- **No async runtime, no web framework, no TLS server.** Fourteen external
  crates. See [Architecture](Architecture).

**New**

- `breeze-core control` — set a unit from the shell, positionally, without
  `curl` and a JSON body.
- `breeze-core login` — enrol a machine's CLI as its own device.
- `/metrics` in Prometheus format.
- A signed FreeBSD `pkg` repository and the project's first OpenBSD **package**;
  the Python line could only manage a source install there.
- riscv64, ppc64le and s390x as first-class packages rather than
  proof-of-concept builds. See [Ports and architectures](Ports-and-architectures).

**What went away**

- **`/docs`.** No framework, so no generated OpenAPI schema. [REST API](REST-API)
  is the reference and it is complete.
- **The zsh tools**, replaced by subcommands. The flags they took are still
  accepted.
- **Brotli.** gzip only, deliberately.
- **The ability to loosen some settings** — LAN-only admin approval, the code
  TTL, the token TTL and the clock-skew window are constants now.

---

## Version numbers

4.0.0 follows 3.2.0 because the implementation changed, not because the contract
did. Nothing about the wire format, the store files or the service name moved, so
a client cannot tell which is answering except by `GET /api/version`.

The major bump is a warning about what you are installing, not about what you
will have to change.
