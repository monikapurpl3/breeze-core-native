# Security Policy

Breeze Core controls physical devices and, when exposed, faces the public
internet — security reports are very welcome.

## Reporting a vulnerability

**Please report privately — do not open a public issue.**

Use GitHub's private vulnerability reporting: the repository's **Security** tab
→ **Report a vulnerability**, or
[open a draft advisory](https://github.com/monikapurpl3/breeze-core-native/security/advisories/new).
Include:

- what the issue is and its impact;
- steps or a proof-of-concept to reproduce;
- the affected version and commit (`breeze-core --version` prints both) and how
  you are running it — distribution, container, behind nginx or Caddy, and so
  on.

Please give a reasonable window to fix before any public disclosure. There is
no bounty — this is a hobby project — but credit is gladly given.

## Scope

**In scope:** the v3 login, pairing and the way old logins move to it; the API;
programs and timers; the web UI; the Midea protocol; what the packages set up,
permissions and isolation included; and anything that lets somebody read or
control units who should not.

**Out of scope:** issues that require an already-compromised host or LAN;
self-inflicted misconfiguration contrary to
[Exposing it safely](https://github.com/monikapurpl3/breeze-core-native/wiki/Exposing-it-safely);
and vulnerabilities in third-party dependencies — report those upstream, but do
tell us if we are using them unsafely.

## Known gaps, stated up front

These are documented rather than reported, so nobody needs to spend time
writing them up:

- **No independent audit.** The v3 login is made of well-known parts (Ed25519,
  ML-DSA-65, X25519, ML-KEM-768, SHA3-512, from RustCrypto and AWS-LC) and was
  checked against a second implementation, but how the parts are put together
  has been reviewed by nobody outside the project. The bytes are in
  [DESIGN-v5.md](DESIGN-v5.md), for whoever wants to.
- **Guessing is not slowed down.** The API key has 192 bits and a pairing code
  40, good for five minutes, once, and only from the home network, so it leads
  nowhere. Whoever tries is in the log with their address
  (`breeze-core: refused 203.0.113.5: a wrong API key`), which fail2ban can read.
- **The keys are in files.** `/var/lib/breeze-core` holds the server's identity,
  the API key and your units' keys as they are, readable by the service and by
  root only. Its backups are encrypted.
- **`BREEZE_LEGACY=allow`** brings back what v5 exists to replace: v1 logins are
  a secret that whoever sees it can use, and unencrypted HTTP works with them.
  The server says so at every start.
- **The proxy sees what goes through it.** A reverse proxy ends the encryption,
  so it can read what is said. It cannot make a request or change one.

## Hardening

If you are exposing Breeze Core beyond your LAN,
**[Exposing it safely](https://github.com/monikapurpl3/breeze-core-native/wiki/Exposing-it-safely)**
is the review and go-live checklist, and
**[Reverse proxy and TLS](https://github.com/monikapurpl3/breeze-core-native/wiki/Reverse-proxy-and-TLS)**
has the configurations. Following them closes the common exposure risks.

The most common mistake is **a reverse proxy that passes on the
`X-Forwarded-For` a caller sent**, or adds to it, instead of writing its own.
Then anybody can say they are at home. `breeze-core proxy` sets it up right, and
the server's log shows whom it saw.

## Handling of secrets

- A device's keys are made on the device and never leave it. The server keeps
  the public halves, so reading its files lets nobody in.
- Secrets are compared in **constant time**.
- Files are readable by their owner alone from the moment they exist.
- **No telemetry.** The server connects to your units and to nothing else. The
  one exception is asking Midea for a unit's key, when you ask it to; the
  password for that is used for one login and forgotten.
- No answer of the API contains the API key, a unit's token or its key.
