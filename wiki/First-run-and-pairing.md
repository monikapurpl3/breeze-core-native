# First run and pairing

Two things are called pairing. A **unit** is an air conditioner the server learns
about, once. A **device** is a phone, a browser or a command line that somebody
lets in, once each. In that order.

## 1. Start the server

A fresh install listens to its own machine only. For the home network, change
one line in `/etc/breeze-core/breeze-core.env`:

```sh
BREEZE_HOST=0.0.0.0
```

(Behind a [reverse proxy](Reverse-proxy-and-TLS) on the same machine, leave it at
`127.0.0.1`.) Then start it:

```sh
sudo systemctl enable --now breeze-core
sudo rc-update add breeze-core default && sudo rc-service breeze-core start   # Alpine
```

On Windows the installer has done both.

## 2. Find the units

They have to be **on**, and in the same network as the server.

```sh
sudo breeze-core pair
```

It looks for a few seconds, and asks for a name for each one it finds. Give it
none to leave a unit out. You can run it again whenever you like: what is in
already stays as it is.

If one is missing, name its address, which your router knows:

```sh
sudo breeze-core pair --ip 192.168.1.73
```

You can also do this in the web UI or the app, under *Add a unit*, once one of
them is in.

### The key

Most units obey only with a key, and only Midea has it. They give it to **the
account the unit is paired with** in Midea's own app, and to nobody else:

```sh
sudo breeze-core fetch
```

It asks for that account and its password, uses them for one login, and keeps
the units' keys, not the password. After that nothing needs the internet.

- It works with **MSmartHome** (the SmartHome app), and **Meiju** in mainland
  China.
- **NetHome Plus** has given no keys to anybody since August 2026. Pair the unit
  in the MSmartHome app, with an account made there, and use that one.
- If you would rather not sign in from the server,
  [breeze-token](https://aspic.salataputarica.hr.eu.org/breeze-token/) gets the
  same key on any computer in the house, and *Add a unit* takes it.

> **Keep a copy.** Midea may stop giving keys one day, and yours go on working.
> `sudo breeze-core backup` writes everything the server knows into one
> encrypted file.

## 3. Let a phone or a browser in

**A browser:** open `https://<the server's address>:8420`. It warns that it does
not know the certificate, because your server made it itself. Go on.

**A phone:** install [Breeze](https://github.com/monikapurpl3/breeze) and type the
same address.

Both ask for the **API key** first. On the server:

```sh
sudo breeze-core api-key
```

It only lets a device ask to be let in. It then shows a code, like `KEGC-V8P7`,
for five minutes. Say yes to it:

```sh
sudo breeze-core approve KEGC-V8P7
```

or on a device that is in already: *Settings*, *Let a device in*. That has to
happen at home; from outside, nobody can be let in.

The code is worked out by both sides from everything they said to each other. If
the server knows it, nobody sits in between.

## 4. Look at the whole

```sh
sudo breeze-core diag
```

goes through about thirty things, and says for each one that is not well what to
do about it.

## If something does not work

- **No unit found:** it is off, or in another network than the server (a guest
  Wi-Fi, a VLAN). From inside a container:
  [Installing with containers](Installing-with-containers).
- **A unit "is not there":** `breeze-core units` says why.
- **The code is refused:** it is good for five minutes, and once. Have the device
  show a new one.
- **"That can only be done from the home network":** you are at home and it does
  not think so? Then a proxy does not say who you are:
  [Reverse proxy and TLS](Reverse-proxy-and-TLS).

More: [Troubleshooting](Troubleshooting).
