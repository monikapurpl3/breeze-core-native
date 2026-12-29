# Configuration

There is little to set. What there is comes from the environment, which the
packages read from **`/etc/breeze-core/breeze-core.env`**. Restart the service
after a change. `breeze-core help` lists the same.

| Setting | | |
|---|---|---|
| `BREEZE_HOST` | `127.0.0.1` | Where it listens. `127.0.0.1` is this machine only, for a proxy on it. `0.0.0.0` is the home network too |
| `BREEZE_PORT` | `8420` | |
| `BREEZE_NAMES` | | More names and addresses for the server's own certificate, separated by commas |
| `BREEZE_CERT`, `BREEZE_CERT_KEY` | | Your own certificate (with its chain) and its key, PEM, instead of the server's. Both or neither |
| `BREEZE_PROXY` | | A reverse proxy **on another machine or in another container**: its address, or its network (`172.18.0.0/16`), several separated by commas. Its word about who is asking is believed, and it may speak without encryption. One on the same machine needs nothing |
| `BREEZE_LEGACY` | `upgrade` | What logins from before version 5 may do, [see below](#old-logins) |
| `BREEZE_STATE_LOG` | off | Every unit's state in a CSV file, [see below](#the-state-log) |
| `BREEZE_STATE_LOG_INTERVAL` | `5m` | How often: `90s`, `5m`, `1h`. 30 seconds at least |
| `BREEZE_HOME` | `/var/lib/breeze-core` | Where it keeps what it knows. On Windows `%ProgramData%\breeze-core\v5`, in the container images `/etc/breeze-core/v5` |
| `BREEZE_FROM` | `/etc/breeze-core` | 4.x's folder, read once, at the very first start |

The command line has one of its own: `BREEZE_CLI_PROFILE` is the file its login is
in (`~/.config/breeze-core/login.json`, on Windows under `%APPDATA%`).

A word it does not understand is an error, never quietly the default.

## The times

Programs and timers go off by the **clock and time zone of the server**, to the
second. In a container that is UTC until you say otherwise (`TZ`).

## Old logins

`BREEZE_LEGACY` says what logins of version 1 (a token) and 2 (Ed25519) may
do:

| | |
|---|---|
| `upgrade` | Turn themselves into a version 3 login, once, and nothing else. 30 days after version 5 first started, this ends by itself |
| `allow` | Everything, as with 4.x, also without encryption. For the days in which not every phone has been updated. The server says so loudly at every start |
| `refuse` | Nothing |

## The state log

`BREEZE_STATE_LOG=on` writes `states.csv` beside the server's own files, one line
per unit every five minutes: when, which, on or off, mode, temperatures, fan,
flaps, eco, turbo. A name without a path goes to the same folder. Another folder
has to be one the service may write; with systemd:

```ini
# sudo systemctl edit breeze-core
[Service]
LogsDirectory=breeze-core
Environment=BREEZE_STATE_LOG=/var/log/breeze-core/states.csv
```

The file is opened for every round and closed again, so `logrotate` can take it
away at any time. A unit that does not answer has a line that says so, without
temperatures nobody measured.

## What it knows

`/var/lib/breeze-core` is for the service and root alone. Leave the files to the
server: they are written whole, so that a power cut leaves the old one or the
new one.

| | |
|---|---|
| `server.json` | who the server is: its identity, its certificate, the API key |
| `units.json` | the air conditioners, with their tokens and keys |
| `devices.json` | who may come in. Only public keys: nobody gets in with this file |
| `programs.json`, `timers.json` | |

All of it, encrypted, in one file: `breeze-core backup`
([Command-line tools](Command-line-tools#backup-and-restore)).

## The service

The packages run it as the user `breeze`, who can do nothing else: with systemd
it sees its own folder and the network, and that is all. It never needs the
internet, so you can take that away too:

```ini
# sudo systemctl edit breeze-core
[Service]
IPAddressAllow=127.0.0.0/8 ::1/128 192.168.1.0/24
IPAddressDeny=any
```

Then *Add a unit* with a Midea account does not work from the web UI or the app,
because the server cannot ask Midea. `sudo breeze-core fetch` still does: that is
not the service.

## 4.x's settings

`AC_*`, `BREEZE_WORKERS`, `BREEZE_BG_WORKERS`, `BREEZE_KEEP_WARM`, `BREEZE_LOG`
and `BREEZE_DEBUG` are gone, because nothing needs them any more. They do no harm
in the file. What they did in 4.4.0 is in
[the wiki as it was then](https://github.com/monikapurpl3/breeze-core-native/blob/v4.4.0/wiki/Configuration.md).
