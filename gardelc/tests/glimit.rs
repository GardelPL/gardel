//! `glimit` (Task H.16): a rate limiter, a retry schedule and a circuit breaker. The package
//! verifies, every case of `glimit/tests/cases.txt` holds in C, run by `gardelc test`, and a
//! client proves the limits through the contracts alone, while false claims about them are
//! refused.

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
/// accepts every case: buckets, refills and the table's limit, backoff and jitter, and the
/// breaker's states, each against a model in `gen_cases.py`.
#[test]
fn glimit_verifies_and_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_glimit_{}_cache", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("glimit"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GLIMIT_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

/// A client of `glimit` alone, with `source` as its one file, checked under `--strict` and
/// removed.
fn check(name: &str, source: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("gardelc_glimit_{}_{name}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("src")).expect("temporary directory");
    let path = root().join("glimit").canonicalize().expect("the package exists");
    let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
    let manifest = format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\nglimit = {{ path = \"{path}\" }}\n",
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

/// What each part promises, as a client uses it.
const CLIENT: &str = r#"functions CLIENT

feature {ANY}

  -- With a burst of two and no refill, a key is granted at most twice.
  at_most_burst(l: RATE_LIMITER[STRING], k: STRING): BOOL
    require
      fresh: l.size = 0
      two: l.burst = 2
    do
      if l.admits(k) then
        let a = l.take(k)
        if a.admits(k) then not a.take(k).admits(k) else True end
      else
        True
      end
    ensure
      holds: Result
    end

  -- A grant to one key leaves another's count, and a refill starts every count again.
  counts(l: RATE_LIMITER[STRING], k: STRING, j: STRING): BOOL
    require
      admitted: l.admits(k)
      other: not j.equals(k)
    do
      l.take(k).granted(j) = l.granted(j) and l.refill.granted(k) = 0 and l.take(k).granted(k) = l.granted(k) + 1
    ensure
      holds: Result
    end

  -- The table holds no more keys than its limit, after a refill too.
  bounded(l: RATE_LIMITER[STRING]): BOOL
    do
      l.size <= l.limit and l.refill.size <= l.limit
    ensure
      holds: Result
    end

  -- A schedule of three tries allows three.
  three_tries(r: RETRY): BOOL
    require
      three: r.tries = 3
      none_yet: r.attempts = 0
    do
      not r.tried.tried.tried.can_try
    ensure
      holds: Result
    end

  -- Every delay is within the cap, whatever the noise.
  capped(r: RETRY, noise: BYTES): BOOL
    do
      r.delay(noise) <= r.cap and r.delay(BYTES.empty) = r.backoff
    ensure
      holds: Result
    end

  -- The second failure in a row opens a breaker of threshold two, and it lets no call
  -- through until its pause has passed.
  shut(b: CIRCUIT_BREAKER, t: NAT, u: NAT): BOOL
    require
      fresh: b.is_closed and b.failures = 0
      two: b.threshold = 2
      in_time: t <= 1000000000000000
      early: u < t + b.pause
    do
      b.failed(t).is_closed and not b.failed(t).failed(t).allows(u)
    ensure
      holds: Result
    end

  -- A half open breaker lets one trial through at a time, and a success closes it.
  trial(b: CIRCUIT_BREAKER, t: NAT): BOOL
    require
      half: b.is_half_open
      allowed: b.allows(t)
    do
      not b.let_through(t).allows(t) and b.let_through(t).succeeded.allows(t)
    ensure
      holds: Result
    end

end
"#;

#[test]
fn a_client_proves_the_limits_through_the_contracts() {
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
fn false_claims_about_limits_are_refused() {
    let lies = [
        // A burst of three grants a third time.
        (
            "burst",
            claim(
                "l: RATE_LIMITER[STRING], k: STRING",
                "l.size = 0 and l.burst = 3 and l.admits(k) and l.take(k).admits(k)",
                "not l.take(k).take(k).admits(k)",
            ),
        ),
        // A refill need not free a place in the table.
        ("room", claim("l: RATE_LIMITER[STRING]", "l.size = l.limit", "l.refill.size < l.limit")),
        // The third try waits up to twice the base.
        ("delay", claim("r: RETRY, noise: BYTES", "r.attempts = 2", "r.delay(noise) <= r.base")),
        // One failure does not open a breaker of threshold two.
        (
            "open",
            claim(
                "b: CIRCUIT_BREAKER, t: NAT",
                "b.is_closed and b.failures = 0 and b.threshold = 2 and t <= 1000000000000000",
                "not b.failed(t).allows(t)",
            ),
        ),
    ];
    for (name, source) in lies {
        let out = check(&format!("lie_{name}"), &source);
        assert!(!out.status.success(), "{name} must fail:\n{}", all(&out));
        assert!(all(&out).contains("condition `claim` failed"), "{name} must refuse the claim:\n{}", all(&out));
    }
}
