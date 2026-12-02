"""Write ghash/tests/cases.txt: published vectors, then random messages, each expected value
computed here (Python's hashlib, zlib, hmac and uuid, and the reference SipHash and FNV-1a
below), not by ghash.

    python ghash/tests/gen_cases.py > ghash/tests/cases.txt
"""
import hashlib
import hmac
import random
import uuid
import zlib

M64 = (1 << 64) - 1


def fnv1a(data, bits):
    if bits == 32:
        h, prime = 0x811C9DC5, 0x01000193
    else:
        h, prime = 0xCBF29CE484222325, 0x100000001B3
    for x in data:
        h = ((h ^ x) * prime) & ((1 << bits) - 1)
    return h


def rotl(x, n):
    return ((x << n) | (x >> (64 - n))) & M64


def siphash24(key, data):
    """SipHash-2-4 as the reference implementation of Aumasson and Bernstein."""
    k0 = int.from_bytes(key[:8], 'little')
    k1 = int.from_bytes(key[8:], 'little')
    v = [k0 ^ 0x736F6D6570736575, k1 ^ 0x646F72616E646F6D, k0 ^ 0x6C7967656E657261, k1 ^ 0x7465646279746573]

    def rnd():
        v[0] = (v[0] + v[1]) & M64; v[1] = rotl(v[1], 13); v[1] ^= v[0]; v[0] = rotl(v[0], 32)
        v[2] = (v[2] + v[3]) & M64; v[3] = rotl(v[3], 16); v[3] ^= v[2]
        v[0] = (v[0] + v[3]) & M64; v[3] = rotl(v[3], 21); v[3] ^= v[0]
        v[2] = (v[2] + v[1]) & M64; v[1] = rotl(v[1], 17); v[1] ^= v[2]; v[2] = rotl(v[2], 32)

    full = len(data) - len(data) % 8
    for i in range(0, full, 8):
        m = int.from_bytes(data[i:i + 8], 'little')
        v[3] ^= m; rnd(); rnd(); v[0] ^= m
    b = ((len(data) & 0xFF) << 56) | int.from_bytes(data[full:], 'little')
    v[3] ^= b; rnd(); rnd(); v[0] ^= b
    v[2] ^= 0xFF
    rnd(); rnd(); rnd(); rnd()
    return (v[0] ^ v[1] ^ v[2] ^ v[3]).to_bytes(8, 'little')


def h(b):
    return b.hex() if b else '-'


def word(b):
    """A message as a case writes it: `-`, hex, or hex `*` a count for long runs."""
    if len(b) >= 200 and b == b[:1] * len(b):
        return f'{b[:100].hex()}*{len(b) // 100}' if len(b) % 100 == 0 else h(b)
    return h(b)


def one(cmd, b):
    if cmd == 'crc32' or cmd == 'crcbits':
        out = (zlib.crc32(b) & 0xFFFFFFFF).to_bytes(4, 'big').hex()
    elif cmd == 'fnv32':
        out = fnv1a(b, 32).to_bytes(4, 'big').hex()
    elif cmd == 'fnv64':
        out = fnv1a(b, 64).to_bytes(8, 'big').hex()
    elif cmd == 'sha256':
        out = hashlib.sha256(b).hexdigest()
    elif cmd == 'sha512':
        out = hashlib.sha512(b).hexdigest()
    elif cmd == 'uuid':
        out = str(uuid.UUID(bytes=b, version=4))
    return f'{cmd} {word(b)} => {out}'


def two(cmd, a, b):
    if cmd == 'hmac256':
        out = hmac.new(a, b, hashlib.sha256).hexdigest()
    elif cmd == 'hmac512':
        out = hmac.new(a, b, hashlib.sha512).hexdigest()
    elif cmd == 'sip':
        out = siphash24(a, b).hex()
    elif cmd == 'same':
        out = 'true' if a == b else 'false'
    return f'{cmd} {word(a)} {word(b)} => {out}'


# The published values, which the models above must give before anything is written.
assert zlib.crc32(b'123456789') == 0xCBF43926
assert fnv1a(b'', 32) == 0x811C9DC5 and fnv1a(b'a', 32) == 0xE40C292C and fnv1a(b'foobar', 32) == 0xBF9CF968
assert fnv1a(b'', 64) == 0xCBF29CE484222325 and fnv1a(b'a', 64) == 0xAF63DC4C8601EC8C
assert fnv1a(b'foobar', 64) == 0x85944171F73967E8
KEY = bytes(range(16))
assert siphash24(KEY, b'') == bytes.fromhex('310e0edd47db6f72')
assert siphash24(KEY, bytes(range(15))) == (0xA129CA6149BE45E5).to_bytes(8, 'little')
assert siphash24(KEY, bytes(range(63))) == bytes.fromhex('724506eb4c328a95')

out = [
    '# Cases for GHASH_TEST, which `gardelc test ghash` sends on standard input.',
    '#',
    '# Each line is a command, ` => `, and what `ghash` gives for it (see `src/ghash_text.gdl`).',
    '# The expected values were computed by `gen_cases.py` with Python\'s hashlib, zlib, hmac and',
    '# uuid and its own SipHash and FNV-1a, which it first checks against the published values.',
    '',
    '# CRC-32: the check value of "123456789", none, and the pangram; the bits agree.',
    one('crc32', b'123456789'),
    one('crcbits', b'123456789'),
    one('crc32', b''),
    one('crc32', b'The quick brown fox jumps over the lazy dog'),
    '',
    '# FNV-1a: the published values.',
]
for m in [b'', b'a', b'foobar']:
    out += [one('fnv32', m), one('fnv64', m)]
out += ['', '# SHA-256 and SHA-512: the NIST examples, one, two and a million blocks.']
for m in [b'abc', b'', b'abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq',
          b'abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu',
          b'a' * 1000000]:
    out += [one('sha256', m), one('sha512', m)]
out += ['', '# Padding at every boundary: 55, 56, 63, 64, 111, 112, 119, 127 and 128 bytes.']
for n in [55, 56, 57, 63, 64, 65, 111, 112, 113, 119, 120, 127, 128, 129, 191, 192, 255, 256]:
    m = bytes((7 * i + n) % 256 for i in range(n))
    out += [one('sha256', m), one('sha512', m)]

out += ['', '# HMAC: RFC 4231, test cases 1, 2, 3, 4, 6 and 7 (5 truncates its output).']
rfc4231 = [
    (b'\x0b' * 20, b'Hi There'),
    (b'Jefe', b'what do ya want for nothing?'),
    (b'\xaa' * 20, b'\xdd' * 50),
    (bytes(range(1, 26)), b'\xcd' * 50),
    (b'\xaa' * 131, b'Test Using Larger Than Block-Size Key - Hash Key First'),
    (b'\xaa' * 131, b'This is a test using a larger than block-size key and a larger than block-size data. '
                    b'The key needs to be hashed before being used by the HMAC algorithm.'),
]
assert hmac.new(b'Jefe', b'what do ya want for nothing?', hashlib.sha256).hexdigest().startswith('5bdcc146')
for k, m in rfc4231:
    out += [two('hmac256', k, m), two('hmac512', k, m)]
out += ['', '# Keys at the block\'s size, below and above it.']
for n in [0, 63, 64, 65, 127, 128, 129]:
    k = bytes((3 * i + 1) % 256 for i in range(n))
    out += [two('hmac256', k, b'message'), two('hmac512', k, b'message')]

out += ['', '# SipHash-2-4: the reference vectors, key 00..0f and messages 00.. of 0 to 63 bytes.']
for n in range(64):
    out.append(two('sip', KEY, bytes(range(n))))

out += ['', '# The constant-time comparison.']
for a, b in [(b'', b''), (b'a', b'a'), (b'a', b'b'), (b'ab', b'a'), (b'a', b'ab'), (b'secret', b'secret'),
             (b'secret', b'secreT'), (b'Secret', b'secret'), (bytes(32), bytes(32)), (bytes(32), bytes(31) + b'\x01')]:
    out.append(two('same', a, b))

out += ['', '# UUID version 4: the version and variant bits over every value of their bytes.']
rng = random.Random(12)
for i in range(16):
    r = bytearray(rng.randbytes(16))
    r[6] = i * 16 + rng.randrange(16)
    r[8] = (i % 4) * 64 + rng.randrange(64)
    out.append(one('uuid', bytes(r)))
out.append(one('uuid', bytes(16)))
out.append(one('uuid', b'\xff' * 16))

out += ['', '# Random messages of every length up to 300, for each hash.']
rng = random.Random(2026)
for n in range(301):
    m = rng.randbytes(n)
    cmd = ['crc32', 'fnv32', 'fnv64', 'sha256', 'sha512'][n % 5]
    out.append(one(cmd, m))
    if n % 3 == 0:
        out.append(two('sip', rng.randbytes(16), m))
    if n % 7 == 0:
        out.append(two(['hmac256', 'hmac512'][n % 2], rng.randbytes(n % 150), m))
    if n % 4 == 0:
        out.append(one('crcbits', m))

print('\n'.join(out))
