# Authentication and pairing

Who may control your air conditioners, and how the server knows.

## In short

- Every phone, browser and command line is a **device** of its own, let in by
  somebody at home, and can be put out alone.
- A device has **two private keys that never leave it**. The server has the two
  public halves.
- **The server proves itself too**, with two keys of its own, in every login.
- **No secret is ever sent**: not when pairing, not when logging in, not with a
  request.

## The API key is not a password

`sudo breeze-core api-key` shows it. A device needs it to ask to be let in, and
that is all it opens. Somebody who has it can make a code appear on their own
screen. Without somebody at home who approves it, nothing follows.

## Letting a device in

1. The device sends its public keys, and a promise about a random number.
2. The server answers with its own keys and a random number.
3. The device tells its number. It has to be the one it promised.
4. Both work out **the code** from everything that was said, and the device shows
   it: `KEGC-V8P7`, for five minutes.
5. Somebody at home types it: `sudo breeze-core approve KEGC-V8P7`, or on a
   device that is in already, under *Settings*, *Let a device in*.

If there were somebody in between, handing on their own keys to both sides, the
two codes would differ and the server would not know the one on the screen. The
promise in step 1 is there so that nobody can try numbers until the codes agree.

## Who is in

```sh
sudo breeze-core devices
sudo breeze-core revoke 3fb9174f        # the beginning of its number is enough
```

or *Settings*, *Devices* in the web UI and the app. Who is put out is out at once,
also in the middle of a connection.

This, like approving, **works only from the home network** and there is no setting
for that. Who is asking is what the connection says, or the
[proxy](Reverse-proxy-and-TLS) on the same machine. What some other proxy passes
on never counts as coming from home.

## What it is made of

| | |
|---|---|
| encryption | TLS 1.3, and only with X25519MLKEM768 for the key exchange |
| the server's certificate | P-384, made by the server itself, or yours. A device remembers it when it is paired |
| a device's signature | Ed25519 **and** ML-DSA-65, both over the SHA3-512 of the same message. Both have to be right |
| the server's | the same two, with keys of its own |
| logging in | X25519 and ML-KEM-768 together, fresh every time, signed by both sides |
| every request | a counter, and HMAC-SHA3-512 over method, path, counter and body |

**Why two of everything?** Ed25519 and X25519 are old and well understood, and a
large quantum computer would break them. ML-DSA and ML-KEM are made to withstand
one, and are young. Whoever wants in has to break both.

**What a proxy sees.** A reverse proxy ends the encryption, so it can read what is
said. It cannot make a request of its own or change one, because it never learns
the secret.

**No clock is involved.** With 4.x, a phone whose clock was wrong was locked out.
A counter does not care.

All of it down to the bytes, for whoever wants to check it or write another
client: [DESIGN-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/DESIGN-v5.md).
A second implementation in Python, on OpenSSL's cryptography, is in the
repository and is tested against the server. **Nobody outside the project has
audited it.**

## Logins from before version 5

| | |
|---|---|
| **version 1** | a token that is sent with every request. Whoever sees it has it |
| **version 2** | every request signed with Ed25519 (4.x) |

An updated app or browser turns the one it has into a version 3 login by itself.
The old one is gone in the same moment. For that the server takes them for 30
days after version 5 first started, and for nothing else.

- An upgrade replaces the old device and does not add one. If somebody else had
  used your old login for it, your phone would stop working, and you would
  notice. It is also marked in the list.
- A version 1 login may do it from the home network only, because a token proves
  little.

`BREEZE_LEGACY` changes this: `allow` lets old logins do everything, as before,
`refuse` lets them do nothing. See [Configuration](Configuration#old-logins).

## Where the keys are

| | |
|---|---|
| Android | encrypted with a key that is in the phone's Keystore and can't be read out |
| a browser | in its own storage for this one address |
| the command line | `~/.config/breeze-core/login.json`, readable by you only |
| the server | `/var/lib/breeze-core`, readable by the service and root only |

## When a device does not get in

| it says | |
|---|---|
| *The server no longer lets this phone in* | somebody put it out, or the server began anew. Pair it again |
| *it does not speak TLS 1.3 with X25519MLKEM768* | the proxy in front is too old: [Reverse proxy and TLS](Reverse-proxy-and-TLS) |
| the old app: *Can't reach the server* | it is from before version 5. [Update it](Upgrading-to-5) |

The server's log has a line for everybody it turns away, with their address:

```
breeze-core: refused 203.0.113.5: a wrong API key (POST /api/v3/pair)
```
