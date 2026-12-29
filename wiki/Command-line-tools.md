# Command-line tools

One program does everything: `breeze-core`. `breeze-core help` lists all of it.

On the server itself most commands need `sudo`, because what the server knows is
for the service and root alone. They talk to the **running server**, so start it
first.

| | |
|---|---|
| [`units`](#units-and-control) | what they all do |
| [`control`](#units-and-control) | make one do something |
| [`pair`, `fetch`](#pair-and-fetch) | find units, and get their keys |
| [`api-key`, `approve`, `devices`, `revoke`](#who-may-come-in) | who may come in |
| [`diag`](#diag) | is all well? |
| [`backup`, `restore`](#backup-and-restore) | everything in one encrypted file |
| [`proxy`](#proxy) | a name and a certificate |
| [`login`](#from-another-machine) | all this from another machine |
| `serve` | run the server; the service does that |

## Units and control

```
$ sudo breeze-core units
Living room  on, heat, 21.0°, fan auto, flaps both; 20.5° inside, 4.0° outside
Bedroom      off, set to cool, 24.0°, fan low; 21.5° inside, 4.0° outside
```

Then a unit's name, the beginning of it is enough, and what you want in the order
one thinks of it. Leave out what should stay as it is:

```sh
breeze-core control kitchen cool 25.5 both auto turbo 15m
breeze-core control 'living room' heat 21
breeze-core control bedroom off
breeze-core control bedroom 30m            # off in half an hour
```

`breeze-core control` alone explains every word. It answers with what the unit
does now. If the unit did not take something, it says which, and if something
went wrong the exit code is 1, so scripts can tell.

## Pair and fetch

`pair` looks for units and asks for their names.

| | |
|---|---|
| `--ip 192.168.1.73` | only this one |
| `--ip 192.168.1.0/24` | look in this network. For containers, which are in one of their own |
| `--name NAME` | with `--ip`: its name, without being asked |
| `--no-prompt` | ask nothing |

`fetch` gets the key of every unit that has none, from the Midea account it is
paired with. `fetch NAME` gets one again. It asks for the account and the
password; for a script there are `--account`, `--cloud smarthome|meiju` and
`--password-stdin`. [First run and pairing](First-run-and-pairing#the-key) says
why a key is needed.

## Who may come in

```sh
sudo breeze-core api-key                # what a new device asks for first
sudo breeze-core approve KEGC-V8P7      # let in the one that shows this code
sudo breeze-core devices                # everybody who is in
sudo breeze-core revoke 3fb9174f        # put one out
```

The command line is a device too, and lets itself in on the server's own
machine: *command line on …* in the list is this.

## Diag

```sh
sudo breeze-core diag
```

goes through about thirty things: whether the server answers and how fast,
whether it turns away who it should, every unit, the programs, the clock. What is
not well comes with what to do about it. The exit code is 1 if something is bad.

`diag --nerd` also writes everything there is to know about the machine, the
server and the units into a file, for a bug report. No key and no token is in it.
`diag --nerd FILE` says where.

## Backup and restore

```sh
sudo breeze-core backup
sudo breeze-core restore breeze-core-myhost-20261229-231500.breeze-backup
```

A backup is one file with everything the server knows: units and their keys, who
is in, programs, timers, and who the server is. It is encrypted with a passphrase
of at least ten characters (Argon2id and AES-256-GCM), and **without the
passphrase nobody can open it, you neither**.

- `restore` wants the server stopped. It says what is in the file and asks before
  it replaces anything.
- With it, a new machine is the old server: no phone has to pair again.
- Backups from 4.4.0 work too.
- For a script: `--passphrase-stdin`, and `--yes` for `restore`.

## Proxy

`sudo breeze-core proxy` sets up nginx, Apache or Caddy in front of the server,
with a name and a certificate, and asks before every step.
`--dry-run` only shows what it would do; `--undo` takes everything back. More in
[Reverse proxy and TLS](Reverse-proxy-and-TLS).

## From another machine

The same program is a client too. On any machine that has it:

```sh
breeze-core login 192.168.1.10
```

It asks for the API key and shows a code to approve, like a phone. After that
`units`, `control`, `pair` and `diag` work from there, without `sudo`. What is
for the server's own machine (`api-key`, `approve`, `backup`, ...) stays there.

For a script: `echo "$KEY" | breeze-core login ADDRESS --password-stdin`.
