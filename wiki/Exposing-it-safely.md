# Exposing it safely

Breeze Core is for your home, and out of the box nothing outside reaches it. This
page is for when you want to use it from elsewhere.

## The best way is a VPN

WireGuard or Tailscale on the phone, and nothing of this has to be open to the
internet at all. The app finds the server at its home address, just as at home. If
that is possible for you, stop reading here.

## Otherwise: a reverse proxy

nginx, Apache or Caddy, on the same machine, with a name and a certificate.
`sudo breeze-core proxy` sets it up, step by step, and asks before each:
[Reverse proxy and TLS](Reverse-proxy-and-TLS).

**Never forward port 8420 itself on your router.** It would work, because the
server encrypts and asks who is there by itself. But a web server is made for
being poked at by the whole internet all day, and this is not.

## What protects you then

- **Nobody gets in whom somebody at home did not let in.** With the API key alone,
  one gets a code on one's own screen, and nothing else.
- **Letting in and putting out works only from home.** There is no setting that
  changes that.
- **No secret is on its way anywhere.** Not even your proxy learns one, so it can
  read what is said and can't make a request of its own.
- **Whoever records it today** has nothing in ten years either: the key exchange is
  post-quantum, and the server refuses any other. So does the app.
- **The page allows no foreign code**, and no other page may ask the server
  anything.

[Authentication and pairing](Authentication-and-pairing) has the details.

## The one thing that must be right

"From home" is decided by the address a request comes from, and through a proxy the
server knows that only from the proxy. So **the proxy has to write
`X-Forwarded-For` itself, and drop what the caller sent**. Otherwise anybody can
claim to be at home.

- nginx: `proxy_set_header X-Forwarded-For $remote_addr;`, and **not**
  `$proxy_add_x_forwarded_for`
- Caddy: no `trusted_proxies`
- Apache: `ProxyAddHeaders Off` and `RequestHeader set X-Forwarded-For …`

**Try it.** Send a wrong key from outside, with a made-up address:

```sh
curl -H "X-API-Key: wrong" -H "X-Forwarded-For: 192.168.1.5" https://breeze.example.org/api/version
```

The server's log has to show your real address:

```
breeze-core: refused 203.0.113.5: a wrong API key (GET /api/version)
```

If it says `192.168.1.5`, or `127.0.0.1`, close it again and put the proxy right
first.

## Better still

**Let the proxy guard the door as well.** What only home may do can stay at home
twice. `breeze-core proxy` writes this too:

```nginx
location ~ ^/api/auth/(enroll/approve|devices) {
    allow 192.168.0.0/16;
    deny all;
    proxy_pass http://127.0.0.1:8420;
    # and the same headers as everywhere else
}
```

**Slow down whoever guesses.** Guessing leads nowhere here: the key has 192 bits,
and a code is good for five minutes and only from home. But it is noise.
`limit_req` in nginx, or fail2ban on the server's log:

```ini
# /etc/fail2ban/filter.d/breeze-core.conf
[Definition]
failregex = breeze-core: refused <HOST>: a wrong API key
```

**Do not let it ban your own house.** Behind your router everybody at home has one
address, and so has everybody with the same mobile provider. Exempt your own
networks (`ignoreip`), and ban for minutes rather than days.

**Take the internet away from the server.** It does not need it:
[Configuration](Configuration#the-service).

## Before you open it

- [ ] `sudo breeze-core diag` has nothing to say
- [ ] `BREEZE_LEGACY` is not `allow`
- [ ] the log shows real addresses, also when somebody makes one up
- [ ] port 8420 is not forwarded on the router
- [ ] `sudo breeze-core devices` shows nobody you do not know
- [ ] there is a [backup](Command-line-tools#backup-and-restore), on another machine

## What nobody has done

There has been **no independent audit** of version 5's logins. What they are made
of is well known, and how it was put together was checked against a second
implementation, but by the same people. If that is not enough for you, and that is
a good reason, use the VPN.
