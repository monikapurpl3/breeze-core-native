# Architecture

```
  Breeze (Android) ──┐
  a browser ─────────┤  TLS 1.3, post-quantum           TCP :6444, one per unit
  breeze-core … ─────┼────────────▶  breeze-core serve  ────────────▶  air conditioners
  Prometheus ────────┘                one thread
```

One program is the server, the web page's home and the command line. It is one
thread. Every connection, every unit and every timer is a task on it, so nothing
waits for a lock, and nothing waits for anything except the unit it is about.

## What everything follows from

Measured on real units: one answers **one request at a time, in about 718 ms**,
whoever asks and however. Half a second after the greeting it is deaf, and after
30 seconds of silence it hangs up. So the time a person waits is the number of
exchanges times 718 ms, and the whole design is about needing one:

- The connection is always open, so a change never pays for a new one.
- The answer to a change *is* the new state. Nobody reads it back.
- Changes that come while a unit is busy are made one, so ten taps are one more
  exchange and not ten.
- States are read regularly and kept, so a question is answered at once.

## The parts

| | |
|---|---|
| `breeze-unit` | one air conditioner: its language, its connection, how to find it |
| `breeze-login` | version 3 logins, for both ends |
| `breeze-api` | what the server and its clients say to each other |
| `breeze-core` | the server and the command line |
| `breeze-client` | a client: for the web page, the app and the command line |
| `breeze-web` | the web page: Dioxus, compiled to WebAssembly |
| `breeze-app` | the Android app without its screens, which are Jetpack Compose |
| `breeze-midea` | asking Midea for a unit's key |
| `breeze-words` | every sentence, in seven languages |

The server, the page, the app and the command line use the same code for logging
in, for the rules and for the words. They cannot disagree.

## More

- [DESIGN-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/DESIGN-v5.md):
  why it is built like this, and the login down to its bytes.
- [FINDINGS-v5.md](https://github.com/monikapurpl3/breeze-core-native/blob/main/FINDINGS-v5.md):
  every measurement.
- [How 4.x was built](https://github.com/monikapurpl3/breeze-core-native/blob/v4.4.0/wiki/Architecture.md).
