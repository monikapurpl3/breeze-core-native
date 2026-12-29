# Breeze Core

Control **Midea air conditioners** at home, without anybody's cloud: a server with
a web page, an Android app and a command line. What you tap goes from your phone
to your own server to the unit, over your own network, and nowhere else.

This wiki is the full documentation. The
[repository README](https://github.com/monikapurpl3/breeze-core-native) is the
short version.

---

## Pick your starting point

| If you… | Go to |
|---|---|
| already run **4.x** | [Upgrading to 5](Upgrading-to-5) |
| run **Linux** and want updates through your package manager | [Installing from packages](Installing-from-packages) |
| already run **containers** | [Installing with containers](Installing-with-containers) |
| run **Windows** | [Installing on Windows](Installing-on-Windows) |
| run **FreeBSD, NetBSD or OpenBSD** | [Installing on the BSDs](Installing-on-the-BSDs) (4.4.0, for now) |
| run **OPNsense** | [Installing on OPNsense](Installing-on-OPNsense) (4.4.0, for now) |
| want it on an **Android** phone, in Termux | [Installing on Termux](Installing-on-Termux) (4.4.0, for now) |
| run **macOS**, or use **Homebrew** on Linux | [Installing with Homebrew](Installing-with-Homebrew) (4.4.0, for now) |
| run **a Linux without a package** for it | [Installing from source](Installing-from-source) |
| have it installed and want to pair your units | [First run and pairing](First-run-and-pairing) |
| are writing a client, or automating it | [REST API](REST-API) · [Control schema](Control-schema) |
| want to reach it from outside the house | [Exposing it safely](Exposing-it-safely) — read this **first** |
| have something broken | [Troubleshooting](Troubleshooting) |

---

## What it is

| | |
|---|---|
| **The server** | One program, the only part that has to run all the time. It knows your units, lets devices in, and runs programs and timers |
| **The web UI** | A page the server brings along. [Its own page here](The-web-panel) |
| **Breeze** | The [Android app](https://github.com/monikapurpl3/breeze), with a widget and Android Auto |
| **The command line** | The same program again: `breeze-core control kitchen cool 24`. [All commands](Command-line-tools) |

## What you get

- **It is quick.** A tap shows at once, and the unit has done it in three quarters
  of a second, which is the unit's own pace.
- **Programs that run by themselves**: schedules, temperature curves, timers. They
  are the server's, so your phone may be off.
  [Programs, schedules and curves](Programs-schedules-and-curves).
- **Every screen shows the same**, in the same moment.
- **Post-quantum encryption and logins**, and nobody gets in whom somebody at home
  did not let in. [Authentication and pairing](Authentication-and-pairing).
- **It says what is wrong.** `breeze-core diag` goes through everything and says
  what to do.
- **One file, no dependencies**, from a signed repository, so that updates come the
  usual way.
- **Quiet.** No beep unless you want one.

No account, no telemetry, nothing sent anywhere. It is
[AGPL-3.0](https://github.com/monikapurpl3/breeze-core-native/blob/main/LICENSE).

## What it is not

Worth knowing before you invest an evening — the longer version, with the full
trade-off table, is in [Compared to NetHome Plus](Compared-to-NetHome-Plus).

- It needs **a machine that is always on**, and you are now its sysadmin.
- **It cannot begin without Midea.** Units join the Wi-Fi through their app, and
  most need a key that only Midea gives, once. After that nothing needs the
  internet. Keep a backup of the key.
- **Nothing is exposed to the internet by default.** Control from away means a
  VPN (recommended) or a proxy you secure yourself.
- **The feature ceiling is your firmware's.** No filter reset, no energy
  dashboard, and some units silently ignore horizontal swing.
- **The native app is Android-only.** Everything else has the web page.
- **It is not a home-automation platform.** One brand, one job. If you already
  run Home Assistant, its Midea integration may suit you better.
