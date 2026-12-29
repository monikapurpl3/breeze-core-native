"""A second device, written from DESIGN-v5.md and not from the Rust code:
hashlib for SHA3, OpenSSL (3.5 or later) for everything with a key in it. It
pairs with and logs in to `examples/door.rs`, which is the real server side.

    cargo build -p breeze-login --example door
    python tests/reference.py target/debug/examples/door
"""
import hashlib, hmac, os, subprocess, sys, tempfile

T = tempfile.mkdtemp()
P = lambda n: os.path.join(T, n)


def ssl(*a, data=None):
    r = subprocess.run(['openssl', *a], input=data, capture_output=True)
    assert r.returncode == 0, (a, r.stderr.decode())
    return r.stdout


def put(name, b):
    open(P(name), 'wb').write(b)
    return P(name)


def h(what, *fields):
    m = hashlib.sha3_512()
    for f in (b'Breeze Core v3', what.encode(), *fields):
        m.update(len(f).to_bytes(8, 'little') + f)
    return m.digest()


class Key:
    """One key, made by OpenSSL; `raw` bytes of public key at the end of its DER."""
    def __init__(self, kind, raw):
        self.file = P(kind + os.urandom(4).hex())
        ssl('genpkey', '-algorithm', kind, '-out', self.file)
        self.der = ssl('pkey', '-in', self.file, '-pubout', '-outform', 'DER')
        self.head, self.public = self.der[:-raw], self.der[-raw:]


class Device:
    def __init__(self):
        self.ed, self.ml = Key('ED25519', 32), Key('ML-DSA-65', 1952)
        self.public = self.ed.public + self.ml.public
        self.id = h('identity', self.public)[:32]

    def sign(self, role, what):
        m = put('m', h('signature', role, self.id, what))
        return (ssl('pkeyutl', '-sign', '-rawin', '-inkey', self.ed.file, '-in', m)
                + ssl('pkeyutl', '-sign', '-rawin', '-inkey', self.ml.file, '-in', m, '-pkeyopt', 'context-string:Breeze Core v3'))

    def verify(self, public, role, what, signature):
        m = put('m', h('signature', role, h('identity', public)[:32], what))
        for key, pub, sig, opt in [(self.ed, public[:32], signature[:64], []), (self.ml, public[32:], signature[64:], ['-pkeyopt', 'context-string:Breeze Core v3'])]:
            ssl('pkeyutl', '-verify', '-rawin', '-pubin', '-keyform', 'DER', '-inkey', put('pub', key.head + pub), '-in', m, '-sigfile', put('sig', sig), *opt)


door = subprocess.Popen([os.path.abspath(sys.argv[1])], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)


def say(b):
    door.stdin.write(b.hex() + '\n')
    door.stdin.flush()


hear = lambda: door.stdout.readline().strip()

# Pairing.
me, number = Device(), os.urandom(32)
say(me.public + h('promise', number)[:32])
answer = bytes.fromhex(hear())
server, theirs = answer[:1984], answer[1984:]
say(number)
bits = int.from_bytes(h('code', me.public, server, number, theirs)[:8], 'little')
code = ''.join('23456789ABCDEFGHJKLMNPQRSTUVWXYZ'[bits >> 5 * i & 31] for i in range(8))
assert hear() == code[:4] + '-' + code[4:]
print('paired: both say', code)

# Logging in.
x, kem = Key('X25519', 32), Key('ML-KEM-768', 1184)
hello = me.id + os.urandom(32) + x.public + kem.public
say(hello)
reply = bytes.fromhex(hear())
unsigned, signature = reply[:-3373], reply[-3373:]
what = h('login', h('identity', server)[:32], hello, unsigned)
me.verify(server, b'server', what, signature)
name, their_x, ct = unsigned[:16], unsigned[48:80], unsigned[80:]
assert len(ct) == 1088
x_secret = ssl('pkeyutl', '-derive', '-inkey', x.file, '-peerform', 'DER', '-peerkey', put('peer', x.head + their_x))
ssl('pkeyutl', '-decap', '-inkey', kem.file, '-in', put('ct', ct), '-secret', P('secret'))
secret = h('session', what, open(P('secret'), 'rb').read(), x_secret)[:32]
say(name + me.sign(b'device', what))
assert hear() == 'Ok(())'
print('logged in: OpenSSL verified the server, the server verified OpenSSL')

# Speaking.
def request(count, body, path=b'/api/units/7/control?x=1', key=secret):
    m = b''.join(len(f).to_bytes(8, 'little') + f for f in (b'request', count.to_bytes(8, 'little'), b'POST', path, body))
    return f'Breeze3 {name.hex()}.{count}.{hmac.new(key, m, hashlib.sha3_512).digest()[:32].hex()}'.encode()


for header, body, expect in [
    (request(1, b'{"power_state":true}'), b'{"power_state":true}', f'Ok("{me.id.hex()}")'),
    (request(1, b'{"power_state":true}'), b'{"power_state":true}', 'Err(Replayed)'),
    (request(2, b'{"power_state":true}'), b'{"power_state":false}', 'Err(Forged)'),
    (request(2, b'', path=b'/api/other'), b'', 'Err(Forged)'),
    (request(2, b''), b'', f'Ok("{me.id.hex()}")'),
]:
    say(header)
    say(body)
    got = hear()
    assert got == expect, (got, expect)
print('spoke: genuine requests taken; repeated, altered and misdirected ones refused')
