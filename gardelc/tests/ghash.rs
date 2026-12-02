//! `ghash` (Task H.12): CRC-32, FNV-1a, SHA-256, SHA-512, HMAC, SipHash-2-4, a constant-time
//! comparison and UUIDs, all in Gardel. The package verifies, every case of
//! `ghash/tests/cases.txt` holds in C, run by `gardelc test`, and a client proves what the
//! contracts promise, while false claims are refused. CRC-32's table is proven to give the
//! checksum of its definition, over bit vectors (`bv_twin_routines` in `main.rs`).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The package and its test package verify, and `gardelc test` runs the test program, which
/// accepts every case: the published vectors of each hash, padding at every block boundary,
/// the HMAC cases of RFC 4231, `SipHash`'s 64 reference vectors and random messages, each
/// against Python's own in `gen_cases.py`.
#[test]
fn ghash_verifies_and_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_ghash_{}_cache", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("ghash"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GHASH_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

/// A client of `ghash` alone, with `source` as its one file, checked under `--strict` and
/// removed.
fn check(name: &str, source: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("gardelc_ghash_{}_{name}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("src")).expect("temporary directory");
    let path = root().join("ghash").canonicalize().expect("the package exists");
    let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
    let manifest = format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\nghash = {{ path = \"{path}\" }}\n",
        name.replace('_', "-")
    );
    fs::write(dir.join("Gardel.toml"), manifest).expect("manifest");
    fs::write(dir.join("src").join("client.gdl"), source).expect("source file");
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir)
        .env("GARDEL_CACHE_DIR", dir.join("cache"))
        .args(["--project", ".", "--strict"])
        .output()
        .expect("gardelc runs");
    drop(fs::remove_dir_all(&dir));
    out
}

/// What the contracts promise, as a client uses them.
const CLIENT: &str = r"functions CLIENT

feature {ANY}

  -- The fast checksum is the one of the definition.
  checksums(b: BYTES): BOOL
    do
      CRC32.checksum(b) = CRC32.of_bits(b)
    ensure
      holds: Result
    end

  -- Digests and MACs have their lengths.
  lengths(b: BYTES, k: BYTES): BOOL
    require
      small: b.length < 1000000 and k.length < 1000000
    do
      SHA256.digest(b).length = 32 and SHA512.digest(b).length = 64 and HMAC.sha256(k, b).length = 32 and HMAC.sha512(k, b).length = 64
    ensure
      holds: Result
    end

  -- A 32-bit FNV-1a fits in 32 bits, and a UUID is 36 characters.
  sizes(b: BYTES, r: BYTES): BOOL
    require
      sixteen: r.length = 16
    do
      FNV1A.hash32(b) < 4294967296 and UUID.v4(r).byte_length = 36
    ensure
      holds: Result
    end

  -- Equal under the comparison means the same length.
  same(a: BYTES, b: BYTES): BOOL
    require
      equal: CONSTANT_TIME.equal(a, b)
    do
      a.length = b.length
    ensure
      holds: Result
    end

end
";

#[test]
fn a_client_proves_what_the_contracts_promise() {
    let out = check("client", CLIENT);
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
}

/// A client whose one routine `claim` ensures `claim`, given `require`.
fn claim(args: &str, require: &str, claim: &str) -> String {
    format!(
        "functions CLIENT

feature {{ANY}}

  claim({args}): BOOL
    require
      given: {require}
    do
      {claim}
    ensure
      claim: Result
    end

end
"
    )
}

#[test]
fn false_claims_about_hashes_are_refused() {
    let lies = [
        // A SHA-256 digest of 64 bytes.
        ("digest", claim("b: BYTES", "b.length < 1000", "SHA256.digest(b).length = 64")),
        // A checksum known without the bytes.
        ("crc", claim("b: BYTES", "b.length > 0", "CRC32.checksum(b) = 0")),
        // Equal lengths make equal strings.
        ("equal", claim("a: BYTES, b: BYTES", "a.length = b.length", "CONSTANT_TIME.equal(a, b)")),
    ];
    for (name, source) in lies {
        let out = check(&format!("lie_{name}"), &source);
        assert!(!out.status.success(), "{name} must fail:\n{}", all(&out));
        assert!(all(&out).contains("condition `claim` failed"), "{name} must refuse the claim:\n{}", all(&out));
    }
}

/// A law about bits is proven over bit vectors, and a false one is refused with a
/// counterexample, not left unknown.
#[test]
fn bit_laws_are_proven_and_false_ones_refused() {
    let source = |premise: &str| {
        format!(
            "functions CLIENT

feature {{ANY}}

  bit_step(c: U64): U64
    do
      if c & 1 = 1 then (c >> 1) ^ 0xedb88320 else c >> 1 end
    end

specify {{ANY}}

  law halves(x: U64)
    require
      given: {premise}
    do
      True
    ensure
      half: bit_step(x) = x >> 1
    end

end
"
        )
    };
    let out = check("bits_true", &source("x & 1 = 0"));
    assert!(out.status.success(), "{}", all(&out));
    let out = check("bits_false", &source("x < 1000"));
    assert!(!out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("Postcondition Violation"), "{}", all(&out));
}
