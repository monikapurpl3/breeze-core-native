# Installing with containers

Two images, for **amd64 and arm64**:

| Tag | For |
|---|---|
| `ghcr.io/monikapurpl3/breeze-core-native:5.0.0` | running it. Only the program and the time zones; no shell, nothing else |
| `…:5.0.0-debug` | the same with busybox, to find out what is wrong |

There is **no `latest`**, on purpose: nobody wants their heating updated at a
moment nobody chose.

## Start it

[`docker-compose.yml`](https://github.com/monikapurpl3/breeze-core-native/blob/main/packaging/container/docker-compose.yml)
is ready to use; change the address and the time zone. Or by hand:

```sh
docker run -d --name breeze-core --restart unless-stopped \
  -e TZ=Europe/Zagreb \
  -e BREEZE_NAMES=192.168.1.10 \
  -p 192.168.1.10:8420:8420 \
  -v breeze-config:/etc/breeze-core \
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \
  ghcr.io/monikapurpl3/breeze-core-native:5.0.0
```

`192.168.1.10` is this machine's address, twice: where the container is reached,
and what its certificate is good for.

## Find the units, let somebody in

Every command runs in the container:

```sh
docker exec -it breeze-core breeze-core pair --ip 192.168.1.0/24
docker exec -it breeze-core breeze-core fetch
docker exec breeze-core breeze-core api-key
docker exec breeze-core breeze-core approve KEGC-V8P7
docker exec breeze-core breeze-core diag
```

**Why `--ip` and a network?** A container is in a network of its own and has to be
told where your home is. With `--network host`, on Linux, it finds everything by
itself, and you leave out `-p`.

Then as everywhere: [First run and pairing](First-run-and-pairing).

## The time zone matters

Programs go off by the server's clock, and a container's is **UTC until you set
`TZ`**. Everything would then happen at the wrong hour, and nothing would look
wrong. `docker exec breeze-core breeze-core control NAME 30m` answers with the time that
is by the server's clock.

## Updating, also from 4.x

Change the tag and start it again, **with the same volume**. From 4.x that is all:
its units, devices and programs are found in there and taken over, and its files
stay as they are. Version 5 keeps its own in `v5/`, inside the same volume.

The phones need Breeze 3: [Upgrading to 5](Upgrading-to-5).

## Behind a proxy

[`docker-compose.https.yml`](https://github.com/monikapurpl3/breeze-core-native/blob/main/packaging/container/docker-compose.https.yml)
puts Caddy in front, which gets a certificate by itself. What matters there:

- **`BREEZE_PROXY`** is the network the two containers share. Only a proxy from
  there is believed about who is asking. Without it the server turns away what
  comes through, and its log says what to set.
- **Caddy 2.10 or newer**, or nginx with OpenSSL 3.5. The app refuses anything
  older.
- **Does the proxy see real addresses?** With Docker Desktop, and with Docker's
  *userland proxy*, every caller looks like Docker's own gateway. Then everybody
  counts as being at home. Try it from outside with a wrong key, and look at whom
  the log says it refused.

## Backup

```sh
docker exec -it breeze-core breeze-core backup /etc/breeze-core/all.breeze-backup
docker cp breeze-core:/etc/breeze-core/all.breeze-backup .
```

It is encrypted with the passphrase you give it. To put it back, or to move to
another machine, on an empty volume:

```sh
docker run --rm -it -v breeze-config:/etc/breeze-core -v "$PWD":/in:ro \
  ghcr.io/monikapurpl3/breeze-core-native:5.0.0 restore /in/all.breeze-backup
```

## What is in the image

The program, all time zones, and an empty `/etc/breeze-core` that belongs to the
user 1001, whom it runs as. Nothing else, so there is nothing to patch.
