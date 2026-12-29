#!/bin/sh
# What it knows is deliberately KEPT: an upgrade or a reinstall picks it
# straight back up, and Midea may never give a unit's key again. Say how to
# wipe it instead.
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    systemctl daemon-reload >/dev/null 2>&1 || true
fi
if [ -d /etc/breeze-core ] || [ -d /var/lib/breeze-core ]; then
    echo "breeze-core: kept /etc/breeze-core and /var/lib/breeze-core: settings, units and their keys." >&2
    echo "breeze-core: to wipe all of it: rm -rf /etc/breeze-core /var/lib/breeze-core" >&2
fi
exit 0
