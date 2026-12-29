# Control schema

Used identically by the API, the web page, the app and the command line.

| Field | Values |
|---|---|
| `operational_mode` | `AUTO` `COOL` `DRY` `HEAT` `FAN_ONLY` |
| `swing_mode` | `OFF` `VERTICAL` `HORIZONTAL` `BOTH` — two physical flaps. The firmware ignores an unsupported one, and any flap change while the unit is off or warming up to heat; the control reply's `not_applied` says when |
| `target_temperature` | `16.0`–`30.0` in `0.5°` steps (Celsius on the wire; clients may display °F) |
| `fan_speed` | `20` / `40` / `60` / `80` / `100`, plus `102` = auto |
| `beep` | optional `bool` on `POST /control` only — whether the unit chirps on accept. Omitted ⇒ silent. Not part of the returned state. |

`POST /control` applies only the fields present in the body. `beep` defaults
to `false` when omitted (so schedules, curves and older clients stay quiet); a
client sends `beep: true` to make the unit chirp on accept.

## Where the bounds are enforced

In one place, `breeze-api`, which the server, the page, the app and the command line
all share. A program, a timer and a tap can do the same and no more.

Out-of-range or unknown values are refused with `400` and a message naming the
field. An unknown *enum member* is a `400` too — not silently coerced to a
default, which is the failure mode that makes a client look like it worked.

## Reading enum values back

State comes back with the enum **names**, exactly as above — never the
underlying integers. A client that receives `2` instead of `"COOL"` breaks
silently, so `breeze-core diag` checks it on every run.

## Temperatures on the wire

Always Celsius, always in 0.5° steps. °F is a display choice made by each client
and stored per browser or per phone; the server neither knows nor cares which one
you are looking at. A client sending Fahrenheit is a client sending a value
outside 16–30, which is a `400`.
