# Compared to NetHome Plus

NetHome Plus is the vendor app that came with your air conditioner — or one of
its many rebadges: Midea Air, SmartHome, Comfee, Toshiba Home AC Control, and
others that are the same app with a different logo.

This page is about what changes if you run Breeze Core instead, honestly in
both directions.

## The one difference that matters

**Where the command goes.**

NetHome Plus sends it to a vendor server, which sends it to your air
conditioner. Your phone, on your sofa, three metres from the unit, talks to a
datacentre and back.

Breeze Core sends it straight to the unit over your LAN. Nothing leaves the
house.

Everything below follows from that.

| | NetHome Plus | Breeze Core |
|---|---|---|
| the path a command takes | phone → vendor cloud → unit | client → unit |
| works with the internet down | no | **yes** |
| works if the vendor shuts the service off | no | **yes** |
| from the tap to the unit | seconds, variable | about 0.75 s, and that is the unit's own speed |
| who can see your usage | the vendor | you |
| accounts | one, with the vendor | none |
| your data | their servers | one folder on your machine |

## What you give up

Stated first, because a comparison page that only lists wins is an
advertisement.

- **You have to run a server.** A Raspberry Pi, an old laptop, a NAS, a router
  — it needs about 8 MB of disk and as much memory, so almost anything does.
  But it is a thing you maintain, and if it is off, nothing works.
- **Away-from-home access is your problem.** NetHome Plus works from anywhere
  by default, because everything goes via the cloud anyway. Here you need a VPN
  or a reverse proxy — see
  [Exposing it safely](Exposing-it-safely).
- **Setup is longer.** Discovering units, pairing clients, editing a
  configuration file. Call it twenty minutes rather than five.
- **No vendor support.** If it breaks, you read
  [Troubleshooting](Troubleshooting).
- **You still need the vendor's app once**: it brings a unit into the Wi-Fi, and
  most units need a key that only Midea gives, to the account they are paired
  with. Breeze Core asks for it, once.
- **Voice assistants and vendor integrations stop working**, because those go
  through the vendor's account. There is a REST API instead, which is more
  capable and more work.

## What you get

- **It keeps working.** No account to be suspended, no service to be
  discontinued, no app update that drops your model. The protocol is
  implemented locally and cannot be switched off remotely.
- **Every unit on one screen.** The vendor app is built around one unit at a
  time; the page and the app show all of them.
- **Server-side scheduling that does not need a phone.** Schedules, curves and
  timers run in the server. NetHome Plus timers depend on the app and the cloud
  being reachable when they fire.
- **Temperature curves**, which the vendor app has no concept of: a setpoint
  that follows the time of day, interpolated. See
  [Programs, schedules and curves](Programs-schedules-and-curves).
- **A real API.** Anything you can script, you can automate. No cloud API keys,
  no rate limits, no terms of service.
- **Per-client credentials you can revoke.** Each phone and browser has its
  own, revocable individually. There is no shared password.
- **It runs on the hardware you have**: Linux and Windows on x86-64 and ARM64, and
  4.4.0 on a great deal more.
- **No telemetry**, and nothing to opt out of.

## Can I use both?

Yes, mostly — and it is worth knowing the one catch.

A unit answers one request at a time, whoever asks, so the two slow each other
down a little while both are open. Nothing breaks.

Keep the vendor's app installed anyway: you need it to pair a unit again, should
you ever lose its key.

## What Breeze Core does not do

- **It does not control anything but Midea-protocol air conditioners.** Not
  lights, not heat pumps, not other brands. It is one appliance family, done
  properly.
- **It is not a Home Assistant integration.** No dependency on it, and no
  intention. If you already run Home Assistant, its own Midea integrations may
  suit you better; this is for people who want the appliance and not the
  platform.
- **It does not touch the vendor's cloud**, but for asking for a unit's key. Which means it cannot
  do anything that only exists there.

## Is my unit supported?

If NetHome Plus (or a rebadge) controls it over Wi-Fi, very probably. The
units it was made for speak the protocol's versions 2 and 3, and both are handled.
Very old ones (version 1) are not.

The test costs nothing:

```sh
sudo breeze-core pair
```

It lists what answers. If your unit appears, it works. If it does not although it
is on and in the same network, please open an issue with its model.

## Getting started

[First run and pairing](First-run-and-pairing), which assumes nothing.
