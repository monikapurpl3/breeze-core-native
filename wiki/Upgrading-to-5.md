# Upgrading to 5

From 4.x it is an ordinary update. Your units and their keys, your devices,
programs, timers and API key are **taken over at the first start**. 4.x's own
files stay exactly as they are, so going back is installing 4.4.0 again.

## Before you update

**Is it for your system yet?** 5.0 is for **Linux and Windows, on x86-64 and
ARM64**. Everywhere else your package manager keeps offering 4.4.0, which goes
on working, also with the new app. See
[Ports and architectures](Ports-and-architectures).

**The app.** Version 5 takes only the new logins. So every phone needs
**[Breeze 3](https://github.com/monikapurpl3/breeze)**. It works with 4.x too, so
install it first: when the server becomes version 5, it moves itself over, with
the login it has. Nobody has to pair again. Browsers do the same.

- That works for **30 days** after the server's first start with version 5.
  Whoever comes later pairs again.
- An old Breeze (2.x) only says that it can't reach the server. If somebody in
  the house can't update yet, let the old logins in for a while: put
  `BREEZE_LEGACY=allow` into `/etc/breeze-core/breeze-core.env` and restart. The
  server warns about it at every start, because those logins are what version 5
  is there to replace.

**A reverse proxy.** The new app takes nothing less than a post-quantum key
exchange, also from a proxy. That needs **nginx or Apache with OpenSSL 3.5 or
newer, or Caddy 2.10 or newer**. `nginx -V` and `openssl version` tell. With an
older one, browsers still work through it, and the app only at home, by the
server's own address.

- *If the proxy is on another machine or in another container*, tell the server
  whose word to take: `BREEZE_PROXY=192.168.1.5`. One on the same machine needs
  nothing. The server's log says so if it meets one it does not know.

**Scripts.** `curl` with a token no longer controls anything. Use
`breeze-core control`, which also works from another machine; see
[What changed in 5](What-changed-in-5).

## The update

```sh
sudo apt update && sudo apt upgrade        # Debian, Ubuntu
sudo dnf upgrade breeze-core               # Fedora, RHEL and theirs
sudo pacman -Syu                           # Arch
sudo apk upgrade breeze-core               # Alpine
```

On Windows, run the new installer (or let the updater do it). In containers,
change the tag to `5.0.0` and keep the volume.

If the service was running, it is restarted. Its first words are in the log:

```
breeze-core: taking over from 4.x in /etc/breeze-core: 3 units, 15 devices, 2 programs, 0 timers. Its files stay as they are.
breeze-core 5.0.0: 3 units, on https://192.168.1.10:8420
```

Then:

```sh
sudo breeze-core units      # do they all answer?
sudo breeze-core diag       # is everything else well?
```

## What is different afterwards

| | 4.x | 5 |
|---|---|---|
| in a browser | `http://…:8420` | `https://…:8420`; the old address leads there. The browser warns once, because the certificate is the server's own |
| what the server knows | `/etc/breeze-core/*.json` | `/var/lib/breeze-core`, for root and the service only |
| settings | `/etc/breeze-core/breeze-core.env` | the same file. Most of the old settings are gone, because nothing needs them: [Configuration](Configuration) |
| commands | many without `sudo` | with `sudo`, on the server itself |
| on the home network | `BREEZE_HOST=` this machine's address | that still works; `0.0.0.0` is fine now and survives a new address |

## Going back

Install 4.4.0 again. It finds its files as it left them:

```sh
sudo apt install breeze-core=4.4.0-1       # Debian, Ubuntu
sudo dnf downgrade breeze-core-4.4.0       # Fedora, RHEL
```

What was changed or paired since then is only in version 5's folder, so a phone
that moved over has to pair again. Version 5's files stay too: the next update
goes on from them, not from 4.x's.

## Coming from before 4.0

First to 4.4.0: [Upgrading to 4.x](Upgrading-to-4). Then this.
