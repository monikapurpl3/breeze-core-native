# Breeze Core v5: findings

What was measured, found out and got wrong while making v5, with how it was
measured, so that nobody has to find it out again. What v5 is to be is in
[DESIGN-v5.md](DESIGN-v5.md). Added to as the work goes on; the last section
says what is not known yet.

"4.4.0" is the released version. Measured in December 2026 on three real
units, a Windows 11 PC (32 threads) and a Linux server (an 8th-generation
laptop i5).

## The air conditioners

Everything a person waits for is in here. ~190 exchanges, all three units
alike.

| | |
|---|---|
| connecting | ~5 ms |
| the handshake | ~50 ms, now and then 1 s |
| after the handshake | deaf for just over 500 ms: 500 ignored, 520 answered |
| a request in that time | is lost **and starts the wait again**. One every 100 ms got no answer until it stopped |
| a read, or a change | 718 ms; 98 % within 713-760, the rest one cycle later (~1430), about 1 % never |
| what a unit can do | 614 ms |
| four requests at once | 719, 1442, 2165, 2885 ms: one after the other, none lost |
| a second connection | is allowed, and shares the same queue |
| the answer to a change | is the new state |
| silence | the unit hangs up 30 s after the last request |

- So nothing is parallel within a unit, everything is between units, and
  reading the state back after a change is 718 wasted ms.
- A change sent while a routine read is under way waits for it. With a read
  every 3 s, one four-tap change in twelve took a cycle longer. Every 5 s is
  enough to notice the unit's own remote.
- Units refuse things and say so only by not doing them: no flap moves while
  the unit is off, eco is often for cooling only.
- Finding them: a unit answers a broadcast directly, which a firewall drops
  as something nobody asked for. Asking every address one by one works. Both
  together find three units in 1.7 s.

## Why 4.x felt slow

- **It was never the processor.** 4.4.0 used 17.5 s of it in 5 days.
- After half an hour of nobody asking, 4.4.0 lets its connections go. The next
  request pays for a new one: connecting, the handshake, a fixed wait of
  1000 ms, a read. ~1.8 s to see something, ~2.5 s to change something.
- **Opening the app** adds its own: it asks one thing, waits, asks the next,
  and shows nothing until it has the answers. If the first of a server's
  addresses does not answer, it waits for that to fail before it tries the
  second.

What v5 does about each: the connections stay open and the states are read
all along, so there is always an answer; the wait after the handshake is as
long as it has to be; everything a screen shows is one answer, on the same
trip as the end of the login; a client shows what it saw last time before it
asks; all addresses are tried, 150 ms apart.

## v5 next to 4.4.0

### On real units

| | 4.4.0 | v5 |
|---|---|---|
| first look at three units after a start | 1814 ms | 905 ms |
| another look a second later | 721 ms | 1 ms |
| a look after 12 s | 723 ms | 1 ms |
| a change | 748-1468 ms | 747 ms (90 % within 758) |

Changes through v5's web UI, over TLS, from the tap: on the screen within a
few frames, done by the unit after ~780 ms, and on a second browser's screen
in the same moment. Four quick taps: 1.53-1.62 s, two exchanges, in 11 of 12.

The answers are the same. States, abilities, changes and refusals compared on
the three units; 62 requests for programs, timers and settings sent to both,
of which 52 were identical and the rest differed in the words of a refusal, a
random id, and one timer that straddled a second.

### Under load, without units

Every unit's state asked for over and over, on the Windows PC.

| | a second, 32 at once | processor time each |
|---|---|---|
| 4.4.0, unencrypted, v1 token | 55,285 | 120 us |
| v5, unencrypted, v1 token | 38,037 | 25 us |
| v5, TLS 1.3 post-quantum, v3 login | 62,184 | 15 us |

v5 does this on one thread. The encrypted row is the fast one because it is
HTTP/2: many requests in one packet. VTune finds no place where the time goes:
the largest single item of v5's own code is about 2 %, the rest is the
network, the allocator and encryption. There is nothing left worth tuning.

### Opening the web UI

A real Chrome, second visit, median of five, over a line with a delay added
to every trip.

| delay | units on the screen | and current |
|---|---|---|
| 0 ms | 97 ms | 153 ms |
| 50 ms | 159 ms | 338 ms |
| 150 ms | 292 ms | 650 ms |

Before the household was remembered and everything came in one answer, it was
five trips one after the other after the page had loaded, and nothing on the
screen until the third.

## Size and memory

### The server

| | 4.4.0 | v5 |
|---|---|---|
| program, Linux | 3.0 MB | 6.9 MB |
| program, Windows | 2.5 MB | 5.0 MB |
| memory, all of it (Linux) | 6.5 MB | 7.7 MB |
| memory that is its own | 4.4 MB | 1.0 MB |
| threads | 17 | 1 |
| processor time in 40 s of idling | 2.5 ms, units not read | 3.3 ms, units read all along |

- v5 is larger on purpose: built for speed (4.x for size), with TLS and the
  post-quantum cryptography in it. The web UI is 0.37 MB of it, compressed.
- "All of it" counts the program's own file as far as it is in memory, which
  the system can drop and read again. "Its own" is what the program has made.
- Linux numbers are of v5 linked to the system's libc, 4.4.0's of a static
  build. The packages will be static too, and then this is measured again.

### The app

2.6.1 is the whole current app, in Flutter. The other three show one number
and are the least an app of their kind can be: Dioxus drawn by Android's
WebView, as Dioxus does it; Dioxus drawn by Blitz, its own renderer; and
Jetpack Compose, Android's own, around v5's real client core in Rust, which
logs in and asks. Release builds, on a freshly started Android 16 emulator
(x86_64), started cold and taken in turn.

| | 2.6.1, Flutter | empty, WebView | empty, Blitz | empty, Compose and Rust |
|---|---|---|---|---|
| start, until the first picture | 745-772 ms | 805 ms | not known: Android counts its empty window | **390 ms** |
| memory | 78 MB | 150 MB: 83, and 67 in the process that draws web pages | 70 MB | **18 MB** |
| APK | 61.5 MB for three kinds of processor, 18-21 MB of that for each | 4.4 MB for one | 11.3 MB for one | 5.9 MB for one, 5.1 of it the core |
| a screen reader finds | everything | the number | **nothing** | the number |

- Compose is so light because most of what it draws with is in Android
  already, shared by every app. That is why it is the only one of the four
  that starts faster than 2.6.1.
- A whole app will need more than 18 MB, and on a phone every app also has its
  pictures in memory, which this emulator does not count for any of them.
- v5's client, its cryptography included, compiles for Android as it is.
- The WebView is where the memory goes and most of the start, and an app can
  do little about either. With it, 3.0 would start about as fast as 2.6.1 and
  use about twice the memory.
- Whatever draws it: 2.6.1's first picture is an empty one that then waits for
  the server. 3.0's can have the household in it.
- Blitz needs half of the WebView's memory, calls itself a beta with many bugs
  and missing features, and in its stable version tells a screen reader
  nothing on Android. Filmed, it was not visibly quicker than the WebView. Not
  for now. It draws the same Dioxus code, so it can be looked at again when it
  is done.
And then the whole app, 3.0 with everything 2.6.1 does, against 2.6.1. The
same emulator, freshly started; the same household of three pretend units,
2.6.1 at its 4.4.0 and 3.0 at its v5; eleven cold starts of each, the middle
one.

| | 2.6.1 | 3.0 |
|---|---|---|
| start, until the first picture | 839 ms | **634 ms** |
| what is in it | an empty page | the household, as it was last time |
| memory | 84 MB | **31 MB** |
| APK, for three kinds of processor | 61.5 MB | **16.6 MB** |
| permissions, with those the libraries bring along | 8 | 3 |

- The core is not what takes time: its library is loaded, its files are read
  and the first screen, household and all, is there 5 to 15 ms after it was
  asked for. The rest is Android opening a window, and drawing.
- A page with one unit costs some 70 ms the first time. The first version made
  three of them, for swiping, before it showed one: 731 ms. Now the
  neighbours are made once the first is on the screen, and the digits of the
  temperature are made to roll only when they first do.

- The first empty app I measured was a debug build, which is what Dioxus's
  tool makes unless told otherwise. It took twice as long as the release.
- 2.6.1's saved logins can be read by another app with the same id: the
  library that encrypts them is plain Java without Flutter in it.

## Moving over, tried with the real programs

2.6.1 was paired with a real 4.4.0, given settings, and updated to 3.0 in
place; then, with the app open, the server was replaced by a v5 one. In the
end nobody had to pair, type or press anything. On the way there:

- **2.6.1's keys were not read.** Dart writes them as URL-safe base64 without
  padding; the reader wanted the ordinary kind, and so did its test, which was
  written by the same person with the same idea. Everybody would have had to
  pair again. What another program writes is only known from that program.
- **"This server has moved to v3 logins. Update Breeze"**, said the updated
  Breeze, when the server became v5 underneath it. It went on trying its old
  way in. Now it begins again from the start as soon as an old server breaks
  off or says no, and moves over without a word.
- **Five seconds at every start**, against a 4.x server at home. The app first
  tries whether it is a v5 one by now, and a 4.x server lets an encrypted
  greeting hang instead of refusing it. Now it is asked at the same time, in
  plain, for the first word of a v3 login. Whoever says 404 is a 4.x one.
- **An app closed and opened again at once took itself for closed.** Android
  stops the old activity after it has started the new one. They have to be
  counted.
- A button that is given a new description in Compose with
  `clearAndSetSemantics` can be read by a screen reader and no longer pressed.
- What only home may ask must not be asked from elsewhere, not even once to
  find out: behind fail2ban one refusal can shut out the whole house. The
  server says who it thinks is asking; that is asked first.

## v3 logins

| | |
|---|---|
| a login | ~1.2 ms of processor time on either side |
| what it sends | 1280 bytes there, 4541 back, 3389 there |
| checking a request | 2.6-3.2 us |
| the same with a signature on each | 157 us, and 3373 bytes more per request |

- Signing once per login gives nothing up, because the session's secret is
  worked out by both sides and never sent. A proxy that ends the encryption
  sees every request and can neither make one nor change one; a test does
  exactly that. Handing out a secret after the login would have given it to
  the proxy as well.
- The certificate an app sees while it pairs could be somebody else's. So the
  server signs its certificate's key with the identity that the pairing code
  has just proved.
- A revoked device's open stream has to be ended too. Its next request being
  refused is not enough: it does not need one.
- Checked against a second implementation, in Python on OpenSSL, written from
  the design and not from the code.

## Clocks

- 4.x looks at its schedules every half minute, so they went off up to 30 s
  late. Sleeping until the minute turns is exact, and wakes less often.
- 4.x keeps a timer as a time on the wall clock. "In an hour" was an hour
  wrong in the two nights a year when the clocks change. A moment is kept now.
- A time that is skipped in spring happens at the end of the skipped hour; one
  that comes twice in autumn happens once.

## Traps

- `wasm-opt --all-features` uses features no browser has. Name them.
- In Dioxus, `width` on an `<input>` is the HTML attribute, not the style.
- Dioxus tells about "mounted" elements only with a feature switched on.
  Without it a dialog is in the page and never opens, without a word.
- Dialogs are the browser's own `<dialog>`: focus, Escape and the page behind
  are then right without any code.
- Tests that wait for a real minute to turn take a minute. The clock has an
  offset for them, and the waiting itself stays real.
- Measuring two apps while something compiles measures the compiler. Filming
  the screen of an emulator measures the filming. An emulator that has run for
  an hour takes twice as long for everything: start it fresh, take the two in
  turn, and let the app hold back its first picture until it has something in
  it, so that Android's own clock can be used.

## Not known yet

- The web UI in Firefox and Safari; only Chromium so far.
- Moving a 4.x panel's login over in a real browser. The code it uses is
  tested, the browser's part is not.
- A unit that really gets another address from the router.
- `ml-dsa` and `ml-kem`, the post-quantum halves, have not been audited by
  anybody independent. Every use is paired with Ed25519 or X25519, so breaking
  them alone gains nothing.
- How any of this does on a real phone. An emulator is good for comparing two,
  not for the numbers.
- The app in a car, on a phone with a real hinge, and looking for new units.

## Packages and systems

- **One static file for every Linux**, also with aws-lc's C and assembly: zig
  0.16 builds it for musl without a word. x86-64 8.0 MB, ARM64 6.4 MB; the
  packages 3.3 MB. Two zigs that fill their shared cache at the same time can
  wait for each other for ever, at no processor time.
- **Under systemd**, with every restriction there is that lets it work
  (exposure 1.5): a restart takes 64 ms, and replacing the program on a server
  in use took 140 ms from the last answer to the next.
- **Windows gives a program's first thread one megabyte**, and post-quantum
  keys do not fit beside a command line parser there. Everything runs on a
  thread with eight.
- **4.4.0 on Windows could not start on a fresh system**: it wanted
  `VCRUNTIME140.dll`, which is not part of Windows. Static now.
- **What an upgrade finds is not what an installation makes.** The Windows
  service kept 4.x's `AC_CONFIG` through the upgrade and would have begun with
  an empty household; a container keeps its volume and nothing else.
- **Proxies.** X25519MLKEM768 needs OpenSSL 3.5 (Debian 13, Ubuntu 26.04, RHEL
  9.7) or Caddy 2.10. Debian 13's own Caddy is 2.6. Browsers fall back
  silently, so a proxy that is too old looks perfectly well until the app
  refuses it.
- **A refusal has to say what is refused.** The app was given a server's address
  with 4.x's `http://`, tried 4.x's pairing at a v5 server, got a 401 and told
  its user that the key was wrong. Found while taking screenshots.
- **Midea** answers whether it knows an account without a password: MSmartHome
  with 10004, "user route does not exist", for one it does not.
