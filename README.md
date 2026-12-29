<div align="center">

# Breeze Core

**Your air conditioner. Your network. No cloud.**

A server for Midea air conditioners, with a web page, an Android app and a
command line that talk to your units over your own network.

[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/monikapurpl3/breeze-core-native?label=release)](https://github.com/monikapurpl3/breeze-core-native/releases/latest)
[![Runs on](https://img.shields.io/badge/runs%20on-Linux%20·%20Windows%20·%20x86--64%20·%20ARM64-e69138)](https://github.com/monikapurpl3/breeze-core-native/wiki/Ports-and-architectures)
[![Packages](https://img.shields.io/badge/packages-deb%20·%20rpm%20·%20pacman%20·%20apk%20·%20Windows%20setup-6aa84f)](https://aspic.salataputarica.hr.eu.org)
[![Documentation](https://img.shields.io/badge/docs-wiki-8e7cc3)](https://github.com/monikapurpl3/breeze-core-native/wiki)

</div>

![The Breeze Core web UI: air conditioners, each in a different mode](docs/img/web-ui.png)

## Why

The vendor's app sends "make it 23°" to a datacentre and back, to reach a
machine three metres away. Breeze Core cuts that out: **no cloud, no account,
no telemetry**. When your internet is down, your air conditioning still works.

- **It is quick.** A tap shows on the screen at once, and the unit has done it
  in three quarters of a second. That is the unit's own pace: nothing waits
  for anything else.
- **From anything at home**: a browser, the Android app with its widget and
  Android Auto, the command line, `curl`.
- **It runs your programs itself.** Schedules, temperature curves and timers go
  off whether or not your phone is home, charged or awake.
- **Everybody sees the same.** What one does shows on every other screen in the
  same moment.
- **Quiet by default.** No beep unless you ask for one, so a change at 3 a.m.
  wakes nobody.
- **In seven languages**: English, French, Croatian, Italian, Slovenian,
  Serbian and Chinese.

It is **one file with no dependencies at all**, about 8 MB, and it takes about
as much memory while it runs.

## New in version 5

Version 5 is a new program, not 4.x tidied up. What you notice:

- **Post-quantum encryption and logins.** Everything on the network is TLS 1.3
  with X25519MLKEM768, and every device proves who it is with two kinds of
  signature at once, Ed25519 and ML-DSA-65. Nothing secret is ever sent.
- **A new web UI**, and [Breeze 3](https://github.com/monikapurpl3/breeze), a new
  Android app.
- **No waiting at the start.** The app and the page show the household the
  moment they open.

**Coming from 4.x** is installing it. Your units, devices, programs and timers
are taken over at the first start, 4.x's files stay as they are, and going back
is installing 4.4.0 again. Phones need Breeze 3, which moves itself over.
[Upgrading to 5](https://github.com/monikapurpl3/breeze-core-native/wiki/Upgrading-to-5) has the rest.

## Install

**Debian, Ubuntu and their relatives:** add the signed repository, and updates
arrive like all others:

```bash
curl -fsSL https://aspic.salataputarica.hr.eu.org/aspic.asc \
  | sudo gpg --dearmor -o /usr/share/keyrings/aspic.gpg
echo "deb [signed-by=/usr/share/keyrings/aspic.gpg] https://aspic.salataputarica.hr.eu.org/deb stable main" \
  | sudo tee /etc/apt/sources.list.d/aspic.list
sudo apt update && sudo apt install breeze-core

sudo sed -i 's/^BREEZE_HOST=.*/BREEZE_HOST=0.0.0.0/' /etc/breeze-core/breeze-core.env
sudo systemctl enable --now breeze-core    # start it, now and after every restart
sudo breeze-core pair                      # find your air conditioners
sudo breeze-core api-key                   # what a phone or a browser asks for first
```

Then open `https://<server>:8420`. The browser warns about the certificate,
because the server made it itself; behind a name of your own it does not.

**Everything else:** [Fedora, RHEL, Arch and Alpine](https://github.com/monikapurpl3/breeze-core-native/wiki/Installing-from-packages)
· [Windows](https://github.com/monikapurpl3/breeze-core-native/wiki/Installing-on-Windows)
· [containers](https://github.com/monikapurpl3/breeze-core-native/wiki/Installing-with-containers)
· [from source](https://github.com/monikapurpl3/breeze-core-native/wiki/Installing-from-source)
· [single downloads](https://github.com/monikapurpl3/breeze-core-native/releases/latest)

**The app:** [Breeze](https://github.com/monikapurpl3/breeze), for Android.

**macOS, the BSDs, OPNsense, OpenWrt, Termux, Void, Gentoo, 32-bit machines,
RISC-V, POWER and the rest** stay at 4.4.0 for now, and it works with the new
app too. Version 5 comes to them with 5.0.1.
[Ports and architectures](https://github.com/monikapurpl3/breeze-core-native/wiki/Ports-and-architectures) has the list.

## Documentation

Everything lives in the **[wiki](https://github.com/monikapurpl3/breeze-core-native/wiki)**:

|  |  |
|---|---|
| [First run and pairing](https://github.com/monikapurpl3/breeze-core-native/wiki/First-run-and-pairing) | getting from installed to controlling |
| [The web UI](https://github.com/monikapurpl3/breeze-core-native/wiki/The-web-panel) · [Programs, schedules, curves](https://github.com/monikapurpl3/breeze-core-native/wiki/Programs-schedules-and-curves) · [Timers](https://github.com/monikapurpl3/breeze-core-native/wiki/Timers) | using it day to day |
| [REST API](https://github.com/monikapurpl3/breeze-core-native/wiki/REST-API) · [Control schema](https://github.com/monikapurpl3/breeze-core-native/wiki/Control-schema) · [Configuration](https://github.com/monikapurpl3/breeze-core-native/wiki/Configuration) | writing a client, automating it |
| [Exposing it safely](https://github.com/monikapurpl3/breeze-core-native/wiki/Exposing-it-safely) · [Reverse proxy and TLS](https://github.com/monikapurpl3/breeze-core-native/wiki/Reverse-proxy-and-TLS) | reaching it from outside the house |
| [Troubleshooting](https://github.com/monikapurpl3/breeze-core-native/wiki/Troubleshooting) | when something is off |
| [Architecture](https://github.com/monikapurpl3/breeze-core-native/wiki/Architecture) · [Building and releasing](https://github.com/monikapurpl3/breeze-core-native/wiki/Building-and-releasing) · [Ports and architectures](https://github.com/monikapurpl3/breeze-core-native/wiki/Ports-and-architectures) | working on it |
| [Version history](https://github.com/monikapurpl3/breeze-core-native/wiki/Version-history) | what each release actually gave you |

## Honest limits

It needs a machine that is always on, and you look after it. Units join the
Wi-Fi through the vendor's app, and most of them obey only with a key, which
Midea gives to the account they are paired with: `breeze-core fetch` asks for it
**once**, and after that nothing needs the internet. Keep a backup of it
(`breeze-core backup`), because Midea may stop giving them. Nothing can be
reached from outside your home until you set that up. What your unit's
firmware cannot do, this cannot either. The app is for Android only. It is one
brand and one job, not a home automation platform.

The whole comparison with the vendor's app, drawbacks included:
[Compared to NetHome Plus](https://github.com/monikapurpl3/breeze-core-native/wiki/Compared-to-NetHome-Plus).

## Security

A device is let in by somebody at home, by name, and can be put out alone. Its
keys never leave it: at every login both sides prove who they are and work out
a fresh secret, which signs every request after that. Nobody in between can
make a request or change one, a reverse proxy of your own included.
[How it works](https://github.com/monikapurpl3/breeze-core-native/wiki/Authentication-and-pairing), down to the bytes:
[DESIGN-v5.md](DESIGN-v5.md).

The cryptography is made of well-known libraries, and was checked against a
second implementation. It has had **no independent audit**. Before you let
anything in from the internet, read
**[Exposing it safely](https://github.com/monikapurpl3/breeze-core-native/wiki/Exposing-it-safely)**.

Found a hole? [SECURITY.md](SECURITY.md), privately, please.

## Licence

[AGPL-3.0-or-later](LICENSE).

The protocol layer is a reimplementation informed by
[msmart-ng](https://github.com/mill1000/midea-msmart) (MIT) and its test
vectors, and by [MideaUART](https://github.com/dudanov/MideaUART) for the
temperature encoding.
