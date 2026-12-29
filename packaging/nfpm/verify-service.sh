#!/usr/bin/env bash
# The packaged service under a real systemd, sandbox and all: 4.4.0 running,
# upgraded in place, and then back again.
#
#   ./packaging/nfpm/verify-service.sh
set -euo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
VERSION="$(grep -m1 '^version' crates/breeze-core/Cargo.toml | cut -d'"' -f2)"
MOUNT="$REPO"
case "$MOUNT" in /[a-z]/*) MOUNT="$(echo "$MOUNT" | sed -E 's#^/([a-z])/#\U\1:/#')" ;; esac
export MSYS_NO_PATHCONV=1
trap 'docker rm -f bc-service >/dev/null 2>&1' EXIT
docker rm -f bc-service >/dev/null 2>&1 || true
docker run -d --name bc-service --privileged --cgroupns=host -v /sys/fs/cgroup:/sys/fs/cgroup:rw \
  -v "$MOUNT/packaging/out/pkg:/pkg:ro" almalinux/9-init >/dev/null
sleep 2
docker exec -i -e V="$VERSION" bc-service sh -eu -s <<'IN'
up() { for _ in $(seq 40); do curl -s "http://127.0.0.1:8420/api/health" | grep -q ok && return; sleep 0.25; done; journalctl -u breeze-core --no-pager | tail -20; exit 1; }
echo "-- 4.4.0, running"
rpm -i /pkg/breeze-core-4.4.0-1.x86_64.rpm >/dev/null
printf '{"api_key":"kept-across-the-upgrade","units":[{"name":"Kept","ip":"192.0.2.1","port":6444,"id":7,"token":null,"key":null}]}' > /etc/breeze-core/config.json
chown breeze:breeze /etc/breeze-core/config.json
sed -i 's/^BREEZE_OPTS=.*/BREEZE_OPTS=--behind-proxy/' /etc/breeze-core/breeze-core.env
systemctl enable -q --now breeze-core; up
echo "-- upgraded: 5 runs by itself, with 4.4.0's own settings file"
rpm -U "/pkg/breeze-core-$V-1.x86_64.rpm" >/dev/null 2>&1; sleep 1; up
systemctl is-active breeze-core; systemctl is-enabled breeze-core
breeze-core units
curl -s -H "X-API-Key: kept-across-the-upgrade" http://127.0.0.1:8420/api/version; echo
test -z "$(find /var/lib/breeze-core ! -user breeze)"
journalctl -u breeze-core --no-pager -o cat | tail -5
systemd-analyze security breeze-core --no-pager | tail -1
echo "-- told to stop it stops at once, and it comes back after a crash"
s=$(date +%s%N); systemctl restart breeze-core; echo "restarted in $(( ($(date +%s%N)-s)/1000000 )) ms"; up
kill -9 "$(systemctl show -p MainPID --value breeze-core)"; sleep 2.5; up
breeze-core devices
echo "-- and back to 4.4.0"
rpm -U --oldpackage /pkg/breeze-core-4.4.0-1.x86_64.rpm >/dev/null 2>&1; systemctl restart breeze-core; sleep 1; up
curl -s -H "X-API-Key: kept-across-the-upgrade" http://127.0.0.1:8420/api/version; echo
echo "ALL WELL"
IN
