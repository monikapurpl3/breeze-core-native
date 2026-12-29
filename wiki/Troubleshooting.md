# Troubleshooting

## Ask it first

```sh
sudo breeze-core diag
```

goes through about thirty things and says, for each that is not well, what to do.
Then:

```sh
sudo breeze-core units                      # why does a unit not answer?
systemctl status breeze-core                # does the server run at all?
sudo journalctl -u breeze-core -n 50        # and what does it say?
```

On Windows the log is `%ProgramData%\breeze-core\logs\service.log`.

## The server does not start

It says why, in the log:

| | |
|---|---|
| `cannot listen on 192.168.1.10:8420` | This machine does not have that address (any more), or something else has the port: `sudo ss -lntp \| grep 8420`. `BREEZE_HOST=0.0.0.0` does not depend on the address |
| `BREEZE_…: "…" is not …` | A setting it does not understand. It does not guess |
| `units.json: …`, `server.json: …` | A file is damaged, or belongs to somebody else. It never starts over by itself, because that would lose what is in there. `sudo chown -R breeze:breeze /var/lib/breeze-core`, or [restore a backup](Command-line-tools#backup-and-restore) |

## A unit does not answer

`breeze-core units` says *not there* and the reason. In this order:

1. It has **no power**, or lost the Wi-Fi. Its own app does not find it either.
2. It is **in another network** than the server: a guest Wi-Fi, a VLAN.
3. It has **a new address**. The server notices, looks for it and follows it by
   itself; that takes a few minutes. A fixed address in the router avoids it.
4. **It needs its key**: `sudo breeze-core fetch`. If it was paired with Midea's
   app again, it has a new key: `sudo breeze-core fetch 'its name'`.
5. **Something else talks to it all the time.** A unit answers one at a time, about
   once in 0.7 seconds, whoever asks. Midea's app in the background or a second
   server slow it down.

What it did last stays on the screen, marked as not there now.

## "The air conditioner didn't accept…"

The unit was asked and said no: this is its firmware. What was measured:

| | |
|---|---|
| **flaps** | not while it is off, and not in the first minutes of heating, until warm air comes. It holds them still so that it does not blow cold air at anybody |
| **eco, often turbo** | in some modes only. Many take eco only while they cool |
| **anything but mode and temperature** | not while it is off |

If it refuses something it should do, flaps while cooling for example, tell us,
with the model.

## A phone or a browser does not get in

| | |
|---|---|
| *Can't reach the server*, in an old Breeze | version 5 needs [Breeze 3](https://github.com/monikapurpl3/breeze). [Upgrading to 5](Upgrading-to-5) |
| *it does not speak TLS 1.3 with X25519MLKEM768* | the proxy is too old for the app. nginx and Apache need OpenSSL 3.5, Caddy 2.10. At home the app can use the server's own address |
| *The server no longer lets this phone in* | somebody put it out, or the server was set up anew. Pair it again |
| the browser warns about the certificate | it is the server's own. That is as it should be, until it has a name and a [proxy](Reverse-proxy-and-TLS), or you give it a [certificate](Configuration) |
| no device is waiting with that code | codes are good for five minutes, and once |
| *that can only be done from the home network* | the server does not see that you are at home: next heading |

## The server thinks I am somebody else

Letting devices in works from home only. Who is asking comes from the connection,
or from the proxy on the same machine. Look at what the server saw:

```sh
sudo journalctl -u breeze-core | grep refused
# breeze-core: refused 203.0.113.5: that can only be done from the home network (…)
```

- **Your own public address, although you are at home:** you opened the name from
  outside, and the router sends you out and back in. Do it at the server's own
  address, or on the server with `sudo breeze-core approve CODE`.
- **The proxy's address:** it runs on another machine, and the server does not know
  it: `BREEZE_PROXY=` its address. The log tells you the first time.
- **`127.0.0.1` for somebody outside:** the proxy does not say who is asking. Put
  that right before anything else: [Reverse proxy and TLS](Reverse-proxy-and-TLS).

## Programs go off at the wrong hour

They go by the **server's** clock and time zone. In a container that is UTC until `TZ`
says otherwise. To see it, `breeze-core control NAME 30m` answers with the time at which
that is, by the server's clock.

## Changes from elsewhere do not show, or only after a while

A proxy holds them back. Nothing may be buffered on `/api/units/stream`; the
server asks nginx for that by itself, and Caddy needs `flush_interval -1`.

## For a bug report

```sh
sudo breeze-core diag --nerd
```

writes one file with everything that helps. No key and no token is in it. Add
what you did, what you saw, and the unit's model:
[issues](https://github.com/monikapurpl3/breeze-core-native/issues).

**Never** post anything from `/var/lib/breeze-core` or 4.x's `config.json`: your
units' keys are in there.
