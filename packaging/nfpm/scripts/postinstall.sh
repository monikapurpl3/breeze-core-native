#!/bin/sh
# Post-install: refresh the service manager, and print the quickstart on a
# first install only.
#
# Nothing here relabels the binary. The Python package had to: its executable
# lived in /usr/lib (a directory of interpreter and dependencies), which is
# lib_t on SELinux and not a domain-transition entrypoint, so the service ran as
# init_t and its writes to /etc/breeze-core were denied silently. One static
# binary goes in /usr/bin, which is already bin_t.
set -e

# Ownership of both directories, enforced here rather than trusted to the
# archive: nfpm's declared owner and group survive into the .deb, .rpm and .apk,
# but its archlinux packager drops them, and a service that runs as breeze then
# cannot write what it has to remember.
# getent where there is one; OpenWrt has none, and its accounts are plain lines
# in /etc/passwd.
if getent passwd breeze >/dev/null 2>&1 || grep -qs '^breeze:' /etc/passwd; then
    chown breeze:breeze /etc/breeze-core /var/lib/breeze-core 2>/dev/null || true
    chmod 750 /etc/breeze-core 2>/dev/null || true
    chmod 700 /var/lib/breeze-core 2>/dev/null || true
    if [ -f /etc/breeze-core/breeze-core.env ]; then
        # Readable by the service, writable only by root: an admin edits it and
        # the daemon only ever reads it.
        chown root:breeze /etc/breeze-core/breeze-core.env 2>/dev/null || true
        chmod 640 /etc/breeze-core/breeze-core.env 2>/dev/null || true
    fi
fi

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    systemctl daemon-reload >/dev/null 2>&1 || true
    START='sudo systemctl enable --now breeze-core'
elif command -v rc-update >/dev/null 2>&1; then
    START='sudo rc-update add breeze-core default && sudo rc-service breeze-core start'
elif [ -x /etc/init.d/breeze-core ] && command -v procd >/dev/null 2>&1; then
    START='/etc/init.d/breeze-core enable && /etc/init.d/breeze-core start'
else
    START='start the breeze-core service with your init system'
fi

# Upgrade vs fresh install: rpm %post passes $1=1 (install) or >=2 (upgrade);
# dpkg postinst passes "configure" with the OLD version in $2 on upgrade (empty
# on a first install); pacman and apk, the new version and then the old one. On
# an upgrade, refresh a running service so the new binary takes effect, and
# skip the banner.
_upgrade=0
case "${1:-}" in
configure | *.*) [ -n "${2:-}" ] && _upgrade=1 ;;
[2-9] | [1-9][0-9]*) _upgrade=1 ;;
esac

if [ "$_upgrade" -eq 1 ]; then
    # From 4.x, and not started since: its files are there and v5's are not.
    if [ -f /etc/breeze-core/config.json ] && [ ! -f /var/lib/breeze-core/server.json ]; then
        cat <<NOTICE

  Breeze Core 5 takes over your units, devices and programs from 4.x by itself,
  at its first start. 4.x's files in /etc/breeze-core stay as they are.

  - Phones need Breeze 3: https://aspic.salataputarica.hr.eu.org/breeze/
    It moves itself over, without pairing again. So do browsers.
  - Behind nginx or Apache, they need OpenSSL 3.5 or newer (Caddy: 2.10) for
    the app to connect: it accepts nothing less than post-quantum encryption.
  - The old apps keep working for as long as you want if you set
    BREEZE_LEGACY=allow in /etc/breeze-core/breeze-core.env.

NOTICE
    fi
    if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
        systemctl try-restart breeze-core >/dev/null 2>&1 || true   # only if running
    elif command -v rc-service >/dev/null 2>&1; then
        rc-service breeze-core status >/dev/null 2>&1 && \
            rc-service breeze-core restart >/dev/null 2>&1 || true
    fi
    exit 0
fi

cat <<BANNER

  Breeze Core is installed.

  1. For the home network, set BREEZE_HOST=0.0.0.0 in
         /etc/breeze-core/breeze-core.env
     or leave it as it is, for a reverse proxy: sudo breeze-core proxy
  2. Start it:
         $START
  3. Find your air conditioners:
         sudo breeze-core pair

  Then open https://<this machine>:8420, or get the app:
  https://aspic.salataputarica.hr.eu.org/breeze/

BANNER
exit 0
