# Installing from packages

Add the repository once, then install and update through your package manager
like anything else. Snippets per distribution live on
[the aspic index](https://aspic.salataputarica.hr.eu.org/); this page is what
they do and what to check afterwards.

**Every package declares no dependencies at all.** It is one static program with
the web page inside, and the same file runs on Debian, Alpine and RHEL alike.

## What you get

| Family | Manager | Version 5, for x86-64 and ARM64 |
|---|---|---|
| Debian · Ubuntu · Mint · Raspberry Pi OS (64-bit) | `apt` | ✅ |
| Fedora · RHEL · AlmaLinux · Rocky · CentOS Stream | `dnf` | ✅ |
| openSUSE · SLES | `zypper` | ✅ the same rpms |
| Arch · Manjaro · EndeavourOS | `pacman` | ✅ |
| Alpine | `apk` | ✅ |

**Everything else has 4.4.0 for now**, from the same repository: 32-bit x86 and
ARM, RISC-V, POWER, s390x and LoongArch in the families above, and Void, Gentoo,
OpenWrt, [the BSDs](Installing-on-the-BSDs), [OPNsense](Installing-on-OPNsense) and
[Termux](Installing-on-Termux). Version 5 comes to them with 5.0.1. The whole list:
[Ports and architectures](Ports-and-architectures).

Also: [Windows](Installing-on-Windows) and
[containers](Installing-with-containers).

## The repository is signed, and that is the point

Five signing keys, because five package managers disagree about what a
signature is:

| Manager | Key |
|---|---|
| apt, dnf, zypper, pacman | GPG (RSA-4096) |
| apk | its own RSA key — apk has no ed25519 option |
| opkg | `usign`, OpenWrt's own signer |
| OpenWrt apk | P-256 ECDSA, as OpenWrt signs its own apk indexes |
| FreeBSD `pkg` | RSA, verifying the catalogue |
| OpenBSD `pkg_add` | `signify` |

**Nothing is signed on the host that serves them.** Packages and indexes are
signed on a workstation and pushed as static files, so a compromise of the
server can serve you something stale or missing but cannot forge a package your
package manager will accept. That is what the key in each snippet is for, and it
is why the snippets add a key rather than passing `--allow-unsigned` or the
equivalent.

The GPG key is RSA-4096 rather than ed25519 because rpm 4.14 — what
RHEL/AlmaLinux/Rocky 8 ship — cannot import an ed25519 key at all. Every release
is installed and started in a container of each supported distribution,
AlmaLinux 8 included, before it is published.

## After installing

The service is there and not started yet.

```sh
# 1. for the home network (not needed behind a reverse proxy on this machine)
sudo sed -i 's/^BREEZE_HOST=.*/BREEZE_HOST=0.0.0.0/' /etc/breeze-core/breeze-core.env

# 2. start it, now and after every restart
sudo systemctl enable --now breeze-core

# 3. find the air conditioners
sudo breeze-core pair
```

On Alpine, step 2 is
`sudo rc-update add breeze-core default && sudo rc-service breeze-core start`.

**It listens to its own machine only until you say otherwise**: something that was
only just installed should not already be on the network. The rest, step by step:
[First run and pairing](First-run-and-pairing).

## Updating

Your package manager does it with everything else. The service is restarted, which
takes a moment, and everything it knows stays. From 4.x:
[Upgrading to 5](Upgrading-to-5).

## Where everything is

| | |
|---|---|
| `/usr/bin/breeze-core` | the program |
| `/etc/breeze-core/breeze-core.env` | [its settings](Configuration) |
| `/var/lib/breeze-core/` | what it knows: units, keys, devices, programs. For the service and root only |
| `/etc/breeze-core/*.json` | 4.x's files, if there were any: read once, never changed |
| `/usr/lib/systemd/system/breeze-core.service` | the service (Alpine: `/etc/init.d/breeze-core`) |
| `/usr/lib/breeze-core/breeze-core` | a link to the program, where versions before 4 had it |

The service runs as the user `breeze`, which the package makes, and can do nothing
but use the network and write its own folder.

## Removing it

```sh
sudo apt remove breeze-core     # or dnf, zypper, pacman, apk
```

**What it knew is kept**, because Midea may never give your units' keys again. To
wipe that as well, once you are sure:

```sh
sudo rm -rf /etc/breeze-core /var/lib/breeze-core
```

## Verifying a package by hand

If you would rather check before installing:

```sh
# deb
dpkg-deb -I breeze-core_*_amd64.deb        # no Depends line
dpkg-deb -c breeze-core_*_amd64.deb        # what it will write

# rpm -- note -K, not --checksig alone
rpm -K breeze-core-*.x86_64.rpm            # signature and digest
rpm -qpR breeze-core-*.x86_64.rpm          # requires: nothing of ours
```

For rpm specifically: query with `rpm -K`. An RSA signature lands in the
package's RSAHEADER and an ed25519 one in DSAHEADER, so a tool looking in the
wrong place reports an unsigned package that is in fact signed.
