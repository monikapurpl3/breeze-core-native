# REST API

What the server, the web page, the app and the command line say to each other, for
whoever writes one more. **To control something from a script, use
[`breeze-core control`](Command-line-tools#units-and-control)**: it does all of
this for you, from any machine.

The address is `https://<server>:8420`: TLS 1.3 with X25519MLKEM768, and nothing
older. On the server itself, `http://127.0.0.1:8420` works too.

## Who may ask

Two things: the **API key**, in `X-API-Key`, which only opens the door to pairing
and to a few numbers; and a **login** as a device that was let in.

```
Authorization: Breeze3 <session>.<count>.<tag>
```

Pairing, logging in and that line are described, down to the bytes, in
[DESIGN-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/DESIGN-v5.md).
[`tests/reference.py`](https://github.com/monikapurpl3/breeze-core-native/blob/main/crates/breeze-login/tests/reference.py)
does all of it in 200 lines of Python, and the crates `breeze-login` and
`breeze-client` are there for Rust. How it is meant:
[Authentication and pairing](Authentication-and-pairing).

## Every endpoint

`open` needs nothing · `key` needs the API key · `full` needs a login ·
`lan` needs the API key **and** has to come from the home network

| | Path | Guard | |
|---|---|---|---|
| `GET` | `/api/health` | open | liveness; the only unauthenticated endpoint |
| `GET` | `/api/version` | key | version, commit, feature list, accepted auth versions |
| `GET` | `/metrics` | key | Prometheus text format |
| `GET` | `/api/units` | full | the configured units |
| `GET` | `/api/units/state` | full | every unit's state in one call |
| `GET` | `/api/units/{id}/state` | full | one unit |
| `POST` | `/api/units/{id}/control` | full | apply the fields present |
| `GET` | `/api/units/{id}/capabilities` | full | what the firmware admits to |
| `GET` | `/api/units/{id}/history` | full | the last 24 hours, from memory |
| `GET` | `/api/units/stream` | full | Server-Sent Events; `?all` for everything a screen shows |
| `GET` | `/api/units/scan` | full | look for units; `?subnet=192.168.1.0/24` to look there |
| `POST` | `/api/units` | full | add a unit |
| `PATCH` | `/api/units/{id}` | full | rename |
| `DELETE` | `/api/units/{id}` | full | remove |
| `GET` | `/api/config` | full | sanitised config — never a secret |
| `GET` | `/api/system` | full | the whole deployment as the server sees it |
| `GET` | `/api/v3/certificate` | key | the server's certificate key, signed by the server |
| `POST` | `/api/v3/pair` | key | begin pairing |
| `POST` | `/api/v3/pair/{pairing}/reveal` | key | tell the number that was promised |
| `GET` | `/api/v3/pair/{pairing}` | key | has somebody approved it? |
| `POST` | `/api/v3/hello` · `/api/v3/finish` | key | log in |
| `POST` | `/api/v3/upgrade` | an old login | turn it into a version 3 one |
| `POST` | `/api/auth/enroll/approve` | **lan** | approve a code |
| `GET` | `/api/auth/devices` | **lan** | enrolled credentials |
| `DELETE` | `/api/auth/devices/{token_id}` | **lan** | revoke one |
| `GET` | `/api/auth/whoami` | full | which credential am I |
| `GET` | `/api/programs` | full | favourites, schedules, curves |
| `POST` | `/api/programs` | full | create one |
| `GET` | `/api/programs/{id}` | full | one |
| `PUT` | `/api/programs/{id}` | full | replace |
| `DELETE` | `/api/programs/{id}` | full | delete |
| `POST` | `/api/programs/{id}/apply` | full | run it now |
| `GET` | `/api/programs/status` | full | scheduler health |
| `GET` | `/api/timers` | full | pending sleep timers; `?kind=all` for starts too |
| `POST` | `/api/timers` | full | create one |
| `DELETE` | `/api/timers/{id}` | full | cancel |
| `GET` | `/api/timers/status` | full | runner health |

## State

```jsonc
{
  "id": "153931628470980",      // a STRING, always -- see below
  "name": "Living Room",
  "ip": "192.168.1.73",
  "online": true,
  "power_state": false,
  "operational_mode": "COOL",   // the enum NAME, never its number
  "target_temperature": 24.0,
  "indoor_temperature": 27.5,   // null if the unit has no probe
  "outdoor_temperature": 27.0,  // null likewise, which is common
  "fan_speed": 102,             // 102 is "auto"
  "swing_mode": "BOTH",
  "eco": false,
  "turbo": false
}
```

**`id` is a string.** Midea device ids exceed 2^53, so a JSON number would be
silently rounded by every JavaScript client on earth. Send it back as a string
too.

**Enum values are names.** `"COOL"`, not `2`. `breeze-core diag` checks this,
because a client that gets a bare integer breaks silently.

`indoor_temperature` and `outdoor_temperature` are nullable and frequently
null. Plenty of units have no outdoor probe; treat absence as normal, not as a
fault.

## Control

`POST /api/units/{id}/control` applies **only the fields present**. Everything
else about the unit is left as it is.

```http
POST /api/units/153931628470980/control
{"operational_mode": "HEAT", "target_temperature": 22.5}
```

The response is the unit's own state after the change — its echo, not what you
asked for. That is what lets an optimistic UI be honest: the client reconciles
against what happened.

It also carries **`not_applied`**: the fields of *this* request that
the unit did not take — one value sent, another reported back. It is always
present, empty when everything was taken, and lists only fields the request
set. Units refuse more than you might expect: no flaps while switched off, none
while warming up to heat, eco only in some modes — see
[Troubleshooting](Troubleshooting). It is compared against what was actually
sent, so a tap overtaken by a later one before the command went out is not
reported as refused. Advertised as the `control_feedback` feature.

```json
{"id": "153931628470980", "operational_mode": "HEAT", "swing_mode": "HORIZONTAL",
 "not_applied": ["swing_mode"], "...": "..."}
```

Fields, bounds and the `beep` rule: [Control schema](Control-schema).

## Status codes

Worth reading, because clients branch on them and the split is not arbitrary:

| Code | When |
|---|---|
| `400` | **an unknown enum member** — `operational_mode`, `swing_mode` |
| `422` | **an out-of-range or invalid number** — temperature, fan speed |
| `401` | missing, wrong or expired credentials |
| `403` | credentials fine, but an admin action came from a non-private address |
| `404` | no such unit, program or timer |
| `421` | a proxy the server does not know passed it on: [`BREEZE_PROXY`](Reverse-proxy-and-TLS) |
| `426` | an old login, or unencrypted HTTP: this server takes version 3 only |
| `503` | the unit is unreachable, or refused the command |

The rule is: a name the server does not recognise is a `400`, a number outside
its range is a `422`.

`503` is the one worth handling deliberately: it means the request was valid and
the *unit* did not cooperate. Retrying may work; sending something different
will not help.

## Live, without asking again and again

`GET /api/units/stream` never ends. It sends a `state` event with a unit's state now
and whenever it changes, whoever changed it.

**`?all`** sends more, for a screen: first one `household` event with everything
there is to show (units, what each can do, programs, timers, the server's own
addresses at home), and the same again whenever something other than a state
changed. An empty `devices` event says that somebody was let in or put out.

Nothing in between may hold it back: `proxy_buffering off` in nginx, which the server
asks for by itself, `flush_interval -1` in Caddy.

## Timers

A client never sends a moment. A sleep timer is asked for in **minutes**:

```http
POST /api/timers
{"unit_ids": ["153931628470980"], "minutes": 45}
```

and, since 4.2.0, a scheduled start as **days from the server's today** and a
time on the **server's** clock:

```http
POST /api/timers
{"unit_ids": ["153931628470980"], "days": 3, "at": "07:30"}
```

The server computes the moment from its own clock and every response carries
`seconds_remaining`, computed server-side, so a client counts down from that
rather than from its own idea of the time. That is deliberate: the alternative
puts the burden of knowing the server's timezone on every client, when the phone
may be in another zone and its clock may be wrong.

A sleep timer's `settings` defaults to switching the unit off, but it is a full
control payload, so "switch to eco in an hour" needs no second feature. A start
only switches the unit on, up to 30 days ahead. A unit has at most one of each,
and every timer says which it is in `kind`.

`GET /api/timers` lists only sleep timers unless it asks for `?kind=all`, so a
client from before 4.2.0 never mistakes a start for a sleep timer. Starts are
advertised as the `timer_at` feature. More: [Timers](Timers).

## Numbers

`GET /metrics` is for Prometheus: temperatures, whether each unit is there, requests
and how long units take. It wants the API key in `X-API-Key`. A scraper has to speak
the key exchange above: Prometheus does since it is built with Go 1.24.

`GET /api/system` is everything the server knows about itself and its machine, and how
*this* request got there. **No secret is in it.**

## When something is refused

```json
{ "detail": "Unknown mode: TELEPORT" }
```

and for a login, more, so that a program knows what to do:

```json
{ "detail": { "error": "no_session", "detail": "log in again", "retryable": true } }
```

`retryable` means: log in again and repeat it. With `false`, a person has to do
something. Never throw a device's keys away because of a refusal: only
`unknown_device`, from a server you reached, means that they are no longer good.
