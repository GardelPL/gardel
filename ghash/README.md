# Gardel hashes (`ghash`)

Hashes, checksums and keyed digests (Task H.12), all written in Gardel: nothing here is foreign code, so nothing is trusted but the compiler.

```toml
[dependencies]
ghash = { path = "../ghash" }
```

## The modules

| Module | What it gives |
| :--- | :--- |
| `CRC32` | `checksum(b)`: the CRC-32 of Ethernet, gzip and PNG, read a byte at a time through a table. `of_bits(b)` is its definition, a bit at a time. |
| `FNV1A` | `hash32(b)` and `hash64(b)`: FNV-1a, a fast hash for tables whose keys a caller cannot choose. |
| `SIPHASH` | `hash(key, b)`: SipHash-2-4, a keyed hash of 64 bits for tables whose keys come from outside. `key(b)` reads a `SIP_KEY` from 16 bytes, which should come from the `Random` command. |
| `SHA256`, `SHA512` | `digest(b)`: 32 and 64 bytes, as FIPS 180-4 defines them. |
| `HMAC` | `sha256(key, message)` and `sha512(key, message)`, as RFC 2104 defines them. |
| `CONSTANT_TIME` | `equal(a, b)`: a comparison that reads every byte, with no early exit for a timing attack to measure. Use it to check a MAC or a token. |
| `UUID` | `v4(random)`: a version 4 UUID from 16 random bytes, as 36 characters. |

```eiffel
-- A token checked in constant time.
CONSTANT_TIME.equal(HMAC.sha256(secret, payload), given)
```

## What is proven

- **CRC-32's table gives the checksum of its definition**, for every input: `checksum`'s `bits` ensures `Result = CRC32.of_bits(b)`. Each table entry is the eight bit steps of its index, and one table step is proven equal to eight bit steps over bit vectors (`table_step`). The proof runs through `gardelc`'s twins of bit routines (Task H.12): a routine made of bit operators is also stated over `bv64`, where Z3 proves such identities in seconds.
- **Lengths:** a SHA-256 digest and an HMAC-SHA-256 are 32 bytes, a SHA-512 digest and an HMAC-SHA-512 64, a UUID 36 characters, and a 32-bit FNV-1a fits in 32 bits.
- **Every read is in bounds**, and every number in its range, as in all Gardel code.

What is not proven, but tested: that each function computes its standard's value. `CONSTANT_TIME.equal`'s contract states only that equal strings have equal lengths.

## Tests

`gardelc test ghash` runs 695 cases from `tests/cases.txt`, which `tests/gen_cases.py` computes with Python's `hashlib`, `zlib`, `hmac` and `uuid` and its own SipHash and FNV-1a, each checked first against its published values:

- the check value of CRC-32, the published FNV-1a values, and the NIST examples of SHA-256 and SHA-512, up to a million bytes;
- padding at every block boundary of both SHA-2 functions;
- RFC 4231's HMAC cases 1 to 4, 6 and 7, and keys below, at and above a block;
- the 64 reference vectors of SipHash-2-4;
- random messages of every length up to 300 for each function.

`gardelc/tests/ghash.rs` runs them, checks a client that proves what the contracts promise, and has false claims refused.

## Not yet

- `HASH` for `STRING` and `BYTES` by SipHash, and a derived `HASH`, wait for `HASH_MAP` (H.4) to have a client.
- SHA-2 and HMAC are written in Gardel, as foreign routines (Phase G) do not exist yet. A native version may later take their place behind the same contracts.
