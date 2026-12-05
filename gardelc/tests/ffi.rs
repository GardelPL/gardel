//! Phase G (FFI) tests: G.1 parser, static checks (`E0501`–`E0508`), N2 IO placement, and formatter.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gardelc_ffi_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temporary directory");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.path.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&p, content).expect("write fixture");
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn gardelc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn check_single(name: &str, file: &str, src: &str) -> Output {
    let d = Dir::new(name);
    let p = d.write(file, src);
    gardelc(&d.path, &[p.to_str().unwrap(), "--inspect", "--no-verify"])
}

#[test]
fn hash_module_type_checks() {
    let src = r#"functions HASH

feature {ANY}

  fnv1a(data: BYTES): U64
    foreign "C" "ghash_fnv1a"
    end

  sha256(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    foreign "C" "ghash_sha256"
    ensure
      digest_length: Result.length = 32
    end

end
"#;
    let out = check_single("hash_ok", "hash.gdl", src);
    assert!(out.status.success(), "HASH should type-check:\n{}", all(&out));
}

#[test]
fn effectful_foreign_in_functions_module_allowed() {
    let ok = r#"functions COUNTER

feature {ANY}

  next: IO[RESULT[IO_ERROR, U64]]
    foreign "C" "gcounter_next"
    end

end
"#;
    let out = check_single("n2_io_foreign", "counter.gdl", ok);
    assert!(
        out.status.success(),
        "N2 effectful foreign in functions module should type-check:\n{}",
        all(&out)
    );

    // A non-foreign IO routine in a `functions` module is still rejected (§11.1).
    let bad = r#"functions BAD_IO

feature {ANY}

  tick: IO[U64]
    do
      IO.now
    end

end
"#;
    let out = check_single("n2_io_non_foreign", "bad_io.gdl", bad);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("IO Boundary Violation"),
        "non-foreign IO routine in functions module must still be rejected:\n{text}"
    );
}

#[test]
fn e0501_foreign_type_not_crossable() {
    let cases = [
        (
            "string_ret",
            r#"functions F
feature {ANY}
  bad(x: STRING): STRING
    foreign "C" "f_str"
    end
end
"#,
        ),
        (
            "list_param",
            r#"functions F
feature {ANY}
  bad(xs: LIST[U64]): U64
    foreign "C" "f_list"
    end
end
"#,
        ),
        (
            "seq_ret",
            r#"functions F
feature {ANY}
  bad(x: U64): SEQ[U64]
    foreign "C" "f_seq"
    end
end
"#,
        ),
        (
            "fn_param",
            r#"functions F
feature {ANY}
  bad(f: U64 -> U64): U64
    foreign "C" "f_fn"
    end
end
"#,
        ),
        (
            "bad_result_err",
            r#"functions F
feature {ANY}
  bad(x: U64): RESULT[STRING_ERROR, U64]
    foreign "C" "f_res_err"
    end
end
"#,
        ),
        (
            "nested_result",
            r#"functions F
feature {ANY}
  bad(x: U64): RESULT[IO_ERROR, RESULT[IO_ERROR, U64]]
    foreign "C" "f_res_nest"
    end
end
"#,
        ),
    ];

    for (tag, src) in cases {
        let out = check_single(&format!("e0501_{tag}"), "f.gdl", src);
        let text = all(&out);
        assert!(
            !out.status.success() && text.contains("E0501: foreign_type_not_crossable"),
            "case {tag} should fail with E0501, got:\n{text}"
        );
    }
}

#[test]
fn e0502_foreign_with_do_or_variant() {
    let with_variant = r#"functions F
feature {ANY}
  bad(x: U64): U64
    variant x
    foreign "C" "f_var"
    end
end
"#;
    let out = check_single("e0502_var", "f.gdl", with_variant);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0502: foreign_with_do"),
        "expected E0502 for variant:\n{text}"
    );

    let with_do = r#"functions F
feature {ANY}
  bad(x: U64): U64
    foreign "C" "f_do"
    do
      x
    end
end
"#;
    let out = check_single("e0502_do", "f.gdl", with_do);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0502: foreign_with_do"),
        "expected E0502 for do:\n{text}"
    );
}

#[test]
fn e0503_foreign_misplaced() {
    let in_module = r#"module BOX
representation {NONE}
  v: U64
feature {ANY}
  bad(x: U64): U64
    foreign "C" "f_mod"
    end
end
"#;
    let out = check_single("e0503_mod", "box.gdl", in_module);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0503: foreign_misplaced"),
        "expected E0503 for module:\n{text}"
    );

    let generic = r#"functions F
feature {ANY}
  bad[A](x: U64): U64
    foreign "C" "f_gen"
    end
end
"#;
    let out = check_single("e0503_gen", "f.gdl", generic);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0503: foreign_misplaced"),
        "expected E0503 for generic:\n{text}"
    );

    let in_reactive = r#"reactive program R
feature {ANY}
  init(args: SEQ[STRING]): STEP[U64]
    do
      Stop(0, Nil)
    end
  step(s: U64, e: EVENT): STEP[U64]
    do
      Stop(0, Nil)
    end
  bad(x: U64): U64
    foreign "C" "f_react"
    end
end
"#;
    let out = check_single("e0503_react", "r.gdl", in_reactive);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0503: foreign_misplaced"),
        "expected E0503 for reactive program:\n{text}"
    );
}

#[test]
fn e0504_foreign_symbol_clash() {
    let d = Dir::new("e0504_clash");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"clash-test\"\nversion = \"0.1.0\"\n",
    );
    d.write(
        "src/a.gdl",
        r#"functions A
feature {ANY}
  f(x: U64): U64
    foreign "C" "shared_sym"
    end
end
"#,
    );
    d.write(
        "src/b.gdl",
        r#"functions B
feature {ANY}
  g(x: I64): I64
    foreign "C" "shared_sym"
    end
end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect", "--no-verify"]);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0504: foreign_symbol_clash"),
        "expected E0504 for symbol clash:\n{text}"
    );
}

#[test]
fn e0505_foreign_ensure_unchecked_and_trusted_ok() {
    let unchecked = r#"functions HASH
feature {ANY}
  sha256(data: BYTES): BYTES
    foreign "C" "ghash_sha256"
    ensure
      ghost_len: Result.model.length = 32
    end
end
"#;
    let out = check_single("e0505_ghost", "hash.gdl", unchecked);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0505: foreign_ensure_unchecked"),
        "expected E0505 for ghost ensure:\n{text}"
    );

    let trusted = r#"functions HASH
feature {ANY}
  sha256(data: BYTES): BYTES
    foreign "C" "ghash_sha256"
    ensure
      digest_length: Result.length = 32
      trusted ghost_len: Result.model.length = 32
    end
end
"#;
    let out = check_single("e0505_trusted", "hash.gdl", trusted);
    assert!(
        out.status.success(),
        "trusted ghost ensure should pass:\n{}",
        all(&out)
    );
}

#[test]
fn e0506_trusted_outside_foreign() {
    let src = r#"functions F
feature {ANY}
  id(x: U64): U64
    do
      x
    ensure
      trusted same: Result = x
    end
end
"#;
    let out = check_single("e0506_trusted", "f.gdl", src);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0506: trusted_outside_foreign"),
        "expected E0506:\n{text}"
    );
}

#[test]
fn e0507_foreign_in_contract() {
    let src = r#"functions HASH
feature {ANY}
  fnv1a(data: BYTES): U64
    foreign "C" "ghash_fnv1a"
    end
  caller(data: BYTES): U64
    do
      fnv1a(data)
    ensure
      matches_hash: Result = fnv1a(data)
    end
end
"#;
    let out = check_single("e0507_ensure", "hash.gdl", src);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0507: foreign_in_contract"),
        "expected E0507 for foreign call in ensure:\n{text}"
    );
}

#[test]
fn e0508_foreign_symbol_invalid() {
    for (tag, abi, sym) in [
        ("digit_start", "C", "1bad"),
        ("hyphen", "C", "bad-sym"),
        ("reserved_prefix", "C", "gardel_alloc"),
        ("bad_abi", "Rust", "ok_sym"),
    ] {
        let src = format!(
            "functions F\nfeature {{ANY}}\n  f(x: U64): U64\n    foreign \"{abi}\" \"{sym}\"\n    end\nend\n"
        );
        let out = check_single(&format!("e0508_{tag}"), "f.gdl", &src);
        let text = all(&out);
        assert!(
            !out.status.success() && text.contains("E0508: foreign_symbol_invalid"),
            "case {tag} should fail with E0508, got:\n{text}"
        );
    }
}

#[test]
fn fmt_foreign_and_trusted_roundtrip() {
    let d = Dir::new("fmt_foreign");
    let canonical = r#"functions HASH

feature {ANY}

  fnv1a(data: BYTES): U64
    foreign "C" "ghash_fnv1a"
    end

  sha256(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    foreign "C" "ghash_sha256"
    ensure
      digest_length: Result.length = 32
      trusted ghost_len: Result.model.length = 32
    end

end
"#;
    let p = d.write("hash.gdl", canonical);
    let check = gardelc(&d.path, &["fmt", "--check", p.to_str().unwrap()]);
    assert!(
        check.status.success(),
        "canonical foreign fixture should pass fmt --check:\n{}",
        all(&check)
    );
}

#[test]
fn e0505_contract_arithmetic_needs_trusted() {
    // Contract arithmetic is unbounded; a 64-bit C check could wrap and disagree.
    for (tag, clause) in [
        ("mul", "small: Result * 2 < 10"),
        ("add", "bigger: Result > x + 1"),
        ("sub", "below: x - Result < 5"),
        ("div", "ratio: 100 / x > 0"),
        ("shift", "shifted: Result << 1 > 0"),
        ("neg", "negated: -Result < 0"),
    ] {
        let src = format!(
            "functions F\nfeature {{ANY}}\n  f(x: I64): I64\n    foreign \"C\" \"f_arith\"\n    ensure\n      {clause}\n    end\nend\n"
        );
        let out = check_single(&format!("e0505_arith_{tag}"), "f.gdl", &src);
        let text = all(&out);
        assert!(
            !out.status.success() && text.contains("E0505: foreign_ensure_unchecked"),
            "case {tag} should fail with E0505, got:\n{text}"
        );
    }

    // Trusted arithmetic, a negated literal, and the wrapping and bitwise
    // operators (exact in 64-bit C) are accepted.
    let ok = r#"functions F
feature {ANY}
  f(x: U64): U64
    foreign "C" "f_arith"
    ensure
      trusted bigger: Result > x + 1
      wraps: Result +% 1 >= 0
      masked: Result & 255 <= 255
    end
  g(x: I64): I64
    foreign "C" "g_arith"
    ensure
      above: Result > -1
    end
end
"#;
    let out = check_single("e0505_arith_ok", "f.gdl", ok);
    assert!(
        out.status.success(),
        "trusted, wrapping, bitwise and negated-literal clauses should pass:\n{}",
        all(&out)
    );
}

#[test]
fn e0508_reserved_c_names() {
    for sym in [
        "int", "return", "main", "free", "malloc", "exit", "__x", "_Bad", "make_thing",
        "drop_thing", "string_len", "a__b",
    ] {
        let src = format!(
            "functions F\nfeature {{ANY}}\n  f(x: U64): U64\n    foreign \"C\" \"{sym}\"\n    end\nend\n"
        );
        let out = check_single(&format!("e0508_reserved_{sym}"), "f.gdl", &src);
        let text = all(&out);
        assert!(
            !out.status.success() && text.contains("E0508: foreign_symbol_invalid"),
            "symbol {sym} should fail with E0508, got:\n{text}"
        );
    }
    let src = "functions F\nfeature {ANY}\n  f(x: U64): U64\n    foreign \"C\" \"_lib_f\"\n    end\nend\n";
    let out = check_single("e0508_ok_underscore", "f.gdl", src);
    assert!(out.status.success(), "`_lib_f` is a valid symbol:\n{}", all(&out));
}

const COUNTER: &str = r#"functions COUNTER

feature {ANY}

  next: IO[U64]
    foreign "C" "gcounter_next"
    end

end
"#;

#[test]
fn effectful_foreign_call_outside_io_rejected() {
    // A pure routine may not call an `IO` foreign routine (§11.1).
    let pure_caller = format!(
        "{COUNTER}
functions USER

feature {{ANY}}

  sneaky(n: NAT): NAT
    do
      let x = COUNTER.next
      n
    end

end
"
    );
    let out = check_single("io_call_pure", "f.gdl", &pure_caller);
    let text = all(&out);
    assert!(
        !out.status.success()
            && text.contains("IO Boundary Violation")
            && text.contains("COUNTER.next"),
        "a pure caller of an IO foreign routine must be an IO boundary error:\n{text}"
    );

    // In a program, the call must be sequenced, not nested in an expression.
    let nested = format!(
        "{COUNTER}
program MAIN

feature {{ANY}}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        IO.print_line(COUNTER.next.show)
        IO.exit(0)
      end
    end

end
"
    );
    let out = check_single("io_call_nested", "f.gdl", &nested);
    let text = all(&out);
    assert!(
        !out.status.success()
            && text.contains("IO Boundary Violation")
            && text.contains("sequence it inside `with IO`"),
        "a nested IO foreign call must be rejected:\n{text}"
    );
}

#[test]
fn effectful_foreign_call_sequenced_in_program_verifies() {
    // In Gardel, cross-module references link across files in a project.
    let d = Dir::new("io_call_ok");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"io-call-ok\"\nversion = \"0.1.0\"\n",
    );
    d.write("src/counter.gdl", COUNTER);
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        n <- COUNTER.next
        COUNTER.next
        if n = 0 then
          IO.exit(1)
        else
          IO.exit(0)
        end
      end
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "a sequenced IO foreign call in a program should verify:\n{text}"
    );
}

const HASH_VERIFIED: &str = r#"functions HASH

feature {ANY}

  sha256(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    foreign "C" "ghash_sha256"
    ensure
      digest_length: Result.length = 32
    end

  digest_size(data: BYTES): NAT
    require
      bounded: data.length <= 1_048_576
    do
      sha256(data).length
    ensure
      is_32: Result = 32
    end

end
"#;

fn verify_single(name: &str, src: &str) -> Output {
    let d = Dir::new(name);
    let p = d.write("hash.gdl", src);
    gardelc(&d.path, &[p.to_str().unwrap(), "--inspect"])
}

#[test]
fn pure_foreign_contract_used_by_verifier() {
    // A caller proves its claim from the foreign routine's `ensure`.
    let out = verify_single("verify_ok", HASH_VERIFIED);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "caller of a pure foreign routine should verify:\n{text}"
    );

    // A false claim about the result is refused.
    let out = verify_single(
        "verify_false",
        &HASH_VERIFIED.replace("is_32: Result = 32", "is_31: Result = 31"),
    );
    let text = all(&out);
    assert!(
        text.contains("Postcondition Violation") && text.contains("is_31"),
        "a false claim from a foreign result must fail:\n{text}"
    );

    // The foreign routine's `require` is checked at the call.
    let out = verify_single(
        "verify_req",
        &HASH_VERIFIED.replace(
            "  digest_size(data: BYTES): NAT\n    require\n      bounded: data.length <= 1_048_576\n",
            "  digest_size(data: BYTES): NAT\n",
        ),
    );
    let text = all(&out);
    assert!(
        text.contains("Precondition Violation") && text.contains("bounded"),
        "the foreign `require` must be checked at the call:\n{text}"
    );
}

#[test]
fn unit_results_cross() {
    // `IO[UNIT]` is a C `void` function; `RESULT[IO_ERROR, UNIT]` a status alone.
    let ok = r#"functions LOG

feature {ANY}

  flush: IO[UNIT]
    foreign "C" "glog_flush"
    end

  sync: IO[RESULT[IO_ERROR, UNIT]]
    foreign "C" "glog_sync"
    end

end
"#;
    let out = verify_single("unit_ok", ok);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "UNIT results should cross and verify:\n{text}"
    );

    // A `UNIT` parameter does not (a routine with nothing to pass takes none).
    let bad = "functions F\nfeature {ANY}\n  f(u: UNIT): U64\n    foreign \"C\" \"f_unit\"\n    end\nend\n";
    let out = check_single("unit_param", "f.gdl", bad);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0501: foreign_type_not_crossable"),
        "a UNIT parameter must be E0501:\n{text}"
    );
}

#[test]
fn toml_arrays_only_in_native() {
    // Arrays exist for `[native]`; elsewhere the subset stays the one `gtoml` reads.
    let d = Dir::new("toml_arrays");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"arr-test\"\nversion = \"0.1.0\"\n\n[dependencies]\nx = [\"a\"]\n",
    );
    d.write("src/a.gdl", "functions A\nfeature {ANY}\n  one: NAT\n    do\n      1\n    end\nend\n");
    let out = gardelc(&d.path, &["--project", ".", "--inspect", "--no-verify"]);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("arrays are supported only in the `[native]` table"),
        "an array outside [native] must be refused:\n{text}"
    );
}

// --- Phase G.2: Verifier tests ---

const HASH_MOD: &str = r#"functions HASH

feature {ANY}

  sha256(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    foreign "C" "ghash_sha256"
    ensure
      digest_length: Result.length = 32
    end

end
"#;

#[test]
fn g2_pure_foreign_client_proves_length_and_byte_range() {
    let d = Dir::new("g2_pure_client");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"g2-client\"\nversion = \"0.1.0\"\n",
    );
    d.write("src/hash.gdl", HASH_MOD);
    d.write(
        "src/client.gdl",
        r#"functions CLIENT

feature {ANY}

  first_digest_byte(data: BYTES): U64
    require
      bounded: data.length <= 1_048_576
    do
      let d = HASH.sha256(data)
      d.at(0)
    ensure
      is_octet: Result < 256
    end

  digest_size(data: BYTES): NAT
    require
      bounded: data.length <= 1_048_576
    do
      HASH.sha256(data).length
    ensure
      is_32: Result = 32
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "client should prove digest length and byte range from HASH.sha256:\n{text}"
    );
}

#[test]
fn g2_pure_foreign_cannot_prove_unclaimed_inequality() {
    let d = Dir::new("g2_not_equal");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"g2-neq\"\nversion = \"0.1.0\"\n",
    );
    d.write("src/hash.gdl", HASH_MOD);
    d.write(
        "src/client.gdl",
        r#"functions CLIENT

feature {ANY}

  not_identity(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    do
      HASH.sha256(data)
    ensure
      differs: not Result.equals(data)
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        text.contains("Postcondition Violation") && text.contains("differs"),
        "unclaimed inequality HASH.sha256(x) /= x must fail naming the clause:\n{text}"
    );
}

#[test]
fn g2_contradictory_trusted_ensures_do_not_prove_false_when_uncalled() {
    // Same module: `innocent` never calls `bogus`, so it must NOT prove `False`.
    let same_mod = r#"functions CONTRADICT

feature {ANY}

  bogus(x: U64): U64
    foreign "C" "c_bogus"
    ensure
      trusted is_zero: Result = 0
      trusted is_one: Result = 1
    end

  innocent(x: U64): U64
    do
      x
    ensure
      absurd: False
    end

end
"#;
    let out = verify_single("g2_contra_same", same_mod);
    let text = all(&out);
    assert!(
        text.contains("Postcondition Violation") && text.contains("absurd"),
        "contradictory foreign contract must not prove False in an uncalled sibling:\n{text}"
    );

    // Cross-module: `CLIENT` links `CONTRADICT` (calls `ok`) and never calls `bogus`.
    let d = Dir::new("g2_contra_cross");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"g2-contra\"\nversion = \"0.1.0\"\n",
    );
    d.write(
        "src/contradict.gdl",
        r#"functions CONTRADICT

feature {ANY}

  bogus(x: U64): U64
    foreign "C" "c_bogus"
    ensure
      trusted is_zero: Result = 0
      trusted is_one: Result = 1
    end

  ok(x: U64): U64
    do
      x
    end

end
"#,
    );
    d.write(
        "src/client.gdl",
        r#"functions CLIENT

feature {ANY}

  try_false(x: U64): U64
    do
      CONTRADICT.ok(x)
    ensure
      absurd: False
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        text.contains("Postcondition Violation") && text.contains("absurd"),
        "contradictory foreign contract must not prove False in a client that never calls it:\n{text}"
    );
}

#[test]
fn g2_effectful_foreign_two_calls_cannot_be_proved_equal_but_use_ensure() {
    let d = Dir::new("g2_eff_neq");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"g2-eff\"\nversion = \"0.1.0\"\n",
    );
    d.write(
        "src/rng.gdl",
        r#"functions RNG

feature {ANY}

  next(seed: U64): IO[U64]
    require
      nonzero: seed > 0
    foreign "C" "grng_next"
    ensure
      positive: Result > 0
    end

end
"#,
    );
    // First: proving the `ensure` (`positive`) holds on both calls succeeds.
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  need_positive(n: U64): NAT
    require
      pos: n > 0
    do
      0
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- RNG.next(7)
        b <- RNG.next(7)
        IO.exit(need_positive(a) + need_positive(b))
      end
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "effectful foreign ensure should be assumed on each bound result:\n{text}"
    );

    // Second: claiming two calls with the same argument are equal must be rejected.
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  need_equal(a: U64, b: U64): NAT
    require
      same: a = b
    do
      0
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- RNG.next(7)
        b <- RNG.next(7)
        IO.exit(need_equal(a, b))
      end
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        text.contains("Precondition Violation") && text.contains("same"),
        "two calls of an effectful foreign routine with the same argument must not prove equal:\n{text}"
    );

    // Third: breaking the effectful foreign routine's `require` is rejected.
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- RNG.next(0)
        IO.exit(0)
      end
    end

end
"#,
    );
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        text.contains("Precondition Violation") && text.contains("nonzero"),
        "breaking an effectful foreign routine's require must be rejected:\n{text}"
    );
}

#[test]
fn g2_foreign_in_dependency_package() {
    let d = Dir::new("g2_dep");
    d.write(
        "hash-dep/Gardel.toml",
        "[project]\nname = \"hash-dep\"\nversion = \"0.1.0\"\n",
    );
    d.write("hash-dep/src/hash.gdl", HASH_MOD);

    d.write(
        "app/Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nhash-dep = { path = \"../hash-dep\" }\n",
    );
    d.write(
        "app/src/client.gdl",
        r#"functions CLIENT

feature {ANY}

  digest_len(data: BYTES): NAT
    require
      bounded: data.length <= 1_048_576
    do
      HASH.sha256(data).length
    ensure
      is_32: Result = 32
    end

  first_byte(data: BYTES): U64
    require
      bounded: data.length <= 1_048_576
    do
      HASH.sha256(data).at(0)
    ensure
      is_octet: Result < 256
    end

end
"#,
    );
    let out = gardelc(&d.path.join("app"), &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "client should prove digest length and byte range across a package boundary:\n{text}"
    );
}

#[test]
fn g2_foreign_contract_well_definedness_checked() {
    // Division by zero in `require` must be caught by `Verify_<r>`.
    let bad_req = r#"functions BAD_REQ

feature {ANY}

  f(x: U64): U64
    require
      div_zero: 10 / x > 0
    foreign "C" "c_bad_req"
    end

end
"#;
    let out = verify_single("g2_wf_req", bad_req);
    let text = all(&out);
    assert!(
        text.contains("Division by Zero"),
        "foreign require with unchecked division by zero must fail verification:\n{text}"
    );

    // Out-of-bounds `Result.at(0)` in `ensure` without `Result.length > 0` must be caught.
    let bad_ens = r#"functions BAD_ENS

feature {ANY}

  f(data: BYTES): BYTES
    foreign "C" "c_bad_ens"
    ensure
      first_zero: Result.at(0) = 0
    end

end
"#;
    let out = verify_single("g2_wf_ens", bad_ens);
    let text = all(&out);
    assert!(
        text.contains("Precondition Violation"),
        "foreign ensure with unchecked Result.at(0) must fail verification:\n{text}"
    );
}

const TICKS: &str = r#"functions TICKS

feature {ANY}

  next: IO[U64]
    foreign "C" "gticks_next"
    ensure
      positive: Result > 0
    end

end
"#;

fn ticks_project(name: &str, main: &str) -> Dir {
    let d = Dir::new(name);
    d.write("Gardel.toml", "[project]\nname = \"ticks\"\nversion = \"0.1.0\"\n");
    d.write("src/ticks.gdl", TICKS);
    d.write("src/main.gdl", main);
    d
}

#[test]
fn g3_missing_c_symbol_fails_link_with_e0401_while_inspect_passes() {
    // Without a `[native]` C shim providing `gticks_next`, `--inspect` verifies the
    // contracts cleanly, while a full build fails at `gcc` link time with `E0401`.
    let main = r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        n <- TICKS.next
        IO.exit(0)
      end
    end

end
"#;
    let d = ticks_project("g3_missing_sym", main);
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    assert!(out.status.success(), "checking stays allowed without a shim:\n{}", all(&out));
    let out = gardelc(&d.path, &["--project", "."]);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0401") && text.contains("gticks_next"),
        "a build missing the foreign C symbol must fail at link time with E0401:\n{text}"
    );
}

#[test]
fn g2_effectful_calls_in_every_io_position_verify() {
    // The tail of an `IO` helper, the branches of a bind, a branching action and a helper
    // whose body branches: every position G.1 accepts is translated.
    let main = r#"program MAIN

feature {ANY}

  roll: IO[U64]
    do
      with IO
        TICKS.next
      end
    end

  pick(b: BOOL): IO[U64]
    do
      if b then TICKS.next else TICKS.next end
    end

  need_positive(n: U64): NAT
    require
      pos: n > 0
    do
      0
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        if args.length > 0 then TICKS.next else TICKS.next end
        a <- roll
        b <- pick(True)
        n <- if args.length > 0 then TICKS.next else 7 end
        IO.exit(need_positive(n))
      end
    end

end
"#;
    let d = ticks_project("g2_io_positions", main);
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        out.status.success() && !text.contains("[ERROR]"),
        "every IO position of an effectful foreign call should verify, keeping the ensure through an `if`:\n{text}"
    );

    // The other branch's value is not covered by the foreign `ensure`.
    let bad = main.replace("else 7 end", "else 0 end");
    let d = ticks_project("g2_io_positions_bad", &bad);
    let out = gardelc(&d.path, &["--project", ".", "--inspect"]);
    let text = all(&out);
    assert!(
        text.contains("Precondition Violation") && text.contains("pos"),
        "a branch value outside the ensure must be caught:\n{text}"
    );
}

// ============================================================================
// Phase G.3: C backend, C shims, runtime ensure/range checks, and native build
// ============================================================================

fn run_built_exe(dir: &Path, stem: &str) -> Output {
    let exe = dir
        .join("build")
        .join(format!("{stem}_bin{}", std::env::consts::EXE_SUFFIX));
    Command::new(&exe)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", exe.display()))
}

#[test]
fn g3_ffi_header_command_prints_header() {
    let d = Dir::new("g3_ffi_header");
    let out = gardelc(&d.path, &["ffi-header"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "ffi-header failed:\n{}", all(&out));
    assert!(stdout.contains("#define GARDEL_FFI_OK 0"), "{stdout}");
    assert!(stdout.contains("typedef struct gardel_bytes"), "{stdout}");
    assert!(stdout.contains("gardel_ffi_bytes_new(size_t len)"), "{stdout}");
}

#[test]
fn g3_fnv1a_c_shim_matches_ghash() {
    let ghash_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("ghash");
    let ghash_path = ghash_dir.to_string_lossy().replace('\\', "/");

    let d = Dir::new("g3_fnv1a");
    d.write(
        "Gardel.toml",
        &format!(
            "[project]\nname = \"fnv-check\"\nversion = \"0.1.0\"\n\
             [dependencies]\nghash = {{ path = \"{ghash_path}\", as = \"GH\" }}\n\
             [native]\nc = [\"native/fnv.c\"]\n"
        ),
    );
    d.write(
        "native/fnv.c",
        r#"#include "gardel_ffi.h"

uint64_t c_fnv1a_64(const uint8_t *ptr, size_t len) {
    uint64_t h = 14695981039346656037ULL;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)ptr[i];
        h *= 1099511628211ULL;
    }
    return h;
}
"#,
    );
    d.write(
        "src/cfnv.gdl",
        r#"functions CFNV

feature {ANY}

  hash64(b: BYTES): U64
    foreign "C" "c_fnv1a_64"
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  same(s: STRING): BOOL
    do
      let b = s.to_utf8
      CFNV.hash64(b) = GH::FNV1A.hash64(b)
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let ok = same("") and same("a") and same("foobar") and same("The quick brown fox jumps over the lazy dog")
      with IO
        IO.exit(if ok then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    assert!(d.path.join("build/gardel_ffi.h").is_file(), "gardel_ffi.h should be written");
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "FNV-1a mismatch:\n{}", all(&run));
}

#[test]
fn g3_sha256_broken_ensure_exits_70() {
    let d = Dir::new("g3_sha256_bad");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"sha-bad\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/sha.c\"]\n",
    );
    d.write(
        "native/sha.c",
        r#"#include "gardel_ffi.h"

gardel_bytes bad_sha256(const uint8_t *ptr, size_t len) {
    (void)ptr;
    (void)len;
    gardel_bytes out = gardel_ffi_bytes_new(31);
    for (size_t i = 0; i < 31; i++) out.data[i] = (uint8_t)i;
    return out;
}
"#,
    );
    d.write(
        "src/hash.gdl",
        r#"functions HASH

feature {ANY}

  sha256(data: BYTES): BYTES
    require
      bounded: data.length <= 1_048_576
    foreign "C" "bad_sha256"
    ensure
      digest_length: Result.length = 32
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let d = HASH.sha256("hello".to_utf8)
      with IO
        IO.exit(if d.length = 32 then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(70), "expected exit 70:\n{}", all(&run));
    assert!(
        stderr.contains("error: foreign contract violated: HASH.sha256.digest_length"),
        "expected contract violation message on stderr:\n{stderr}"
    );
}

#[test]
fn g3_result_io_error_ok_and_error_out_unread() {
    let d = Dir::new("g3_result_io");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"res-io\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/res.c\"]\n",
    );
    d.write(
        "native/res.c",
        r#"#include "gardel_ffi.h"

int32_t res_u64(uint8_t ok, uint64_t *out) {
    if (ok) {
        *out = 42;
        return GARDEL_FFI_OK;
    }
    /* Deliberately leave *out untouched on error (N6). */
    return 5;
}

int32_t res_bytes(uint8_t ok, gardel_bytes *out) {
    if (ok) {
        gardel_bytes b = gardel_ffi_bytes_new(3);
        b.data[0] = 'o';
        b.data[1] = 'k';
        b.data[2] = '!';
        *out = b;
        return GARDEL_FFI_OK;
    }
    /* Leave *out unset and allocate nothing on error; reading it would crash on drop. */
    return 13;
}

int32_t res_unit(uint8_t ok) {
    return ok ? GARDEL_FFI_OK : 2;
}
"#,
    );
    d.write(
        "src/ops.gdl",
        r#"functions OPS

feature {ANY}

  get_u64(ok: BOOL): IO[RESULT[IO_ERROR, U64]]
    foreign "C" "res_u64"
    end

  get_bytes(ok: BOOL): IO[RESULT[IO_ERROR, BYTES]]
    foreign "C" "res_bytes"
    end

  ping_res(ok: BOOL): IO[RESULT[IO_ERROR, UNIT]]
    foreign "C" "res_unit"
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  check_u64_ok(r: RESULT[IO_ERROR, U64]): BOOL
    do
      match r
        case Ok(v) then v = 42
        case Error(_) then False
      end
    end

  check_u64_err(r: RESULT[IO_ERROR, U64]): BOOL
    do
      match r
        case Ok(_) then False
        case Error(e) then
          match e
            case OsError(code) then code = 5
            case _ then False
          end
      end
    end

  check_bytes_err(r: RESULT[IO_ERROR, BYTES]): BOOL
    do
      match r
        case Ok(_) then False
        case Error(e) then
          match e
            case OsError(code) then code = 13
            case _ then False
          end
      end
    end

  check_unit_ok(r: RESULT[IO_ERROR, UNIT]): BOOL
    do
      match r
        case Ok(_) then True
        case Error(_) then False
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        r1 <- OPS.get_u64(True)
        r2 <- OPS.get_u64(False)
        r3 <- OPS.get_bytes(False)
        r4 <- OPS.ping_res(True)
        IO.exit(if check_u64_ok(r1) and check_u64_err(r2) and check_bytes_err(r3) and check_unit_ok(r4) then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "RESULT[IO_ERROR, A] failed:\n{}", all(&run));
}

#[test]
fn g3_io_unit_void_shim_runs() {
    let d = Dir::new("g3_io_unit");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"unit-io\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/u.c\"]\n",
    );
    d.write(
        "native/u.c",
        r#"#include "gardel_ffi.h"

static uint64_t hits = 0;

void bump_void(void) {
    hits += 1;
}

uint64_t read_hits(void) {
    return hits;
}
"#,
    );
    d.write(
        "src/bell.gdl",
        r#"functions BELL

feature {ANY}

  ring: IO[UNIT]
    foreign "C" "bump_void"
    end

  count: IO[U64]
    foreign "C" "read_hits"
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        BELL.ring
        BELL.ring
        n <- BELL.count
        IO.exit(if n = 2 then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "IO[UNIT] failed:\n{}", all(&run));
}

#[test]
fn g3_bool_and_char_range_checks_exit_70() {
    // BOOL returning 2 -> range violation, exit 70.
    let d = Dir::new("g3_bad_bool");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"bad-bool\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/bad.c\"]\n",
    );
    d.write(
        "native/bad.c",
        "#include \"gardel_ffi.h\"\nuint8_t ret_two(void) { return 2; }\n",
    );
    d.write(
        "src/bad.gdl",
        "functions BAD\n\nfeature {ANY}\n\n  bad_bool: BOOL\n    foreign \"C\" \"ret_two\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      let b = BAD.bad_bool\n      with IO\n        IO.exit(if b then 0 else 1 end)\n      end\n    end\n\nend\n",
    );
    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(70), "expected exit 70:\n{}", all(&run));
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("error: foreign contract violated: BAD.bad_bool.range"),
        "{}",
        all(&run)
    );

    // CHAR returning 0xD800 -> range violation, exit 70.
    let d = Dir::new("g3_bad_char");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"bad-char\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/bad.c\"]\n",
    );
    d.write(
        "native/bad.c",
        "#include \"gardel_ffi.h\"\nuint32_t ret_surrogate(void) { return 0xD800u; }\n",
    );
    d.write(
        "src/bad.gdl",
        "functions BAD\n\nfeature {ANY}\n\n  bad_char: CHAR\n    foreign \"C\" \"ret_surrogate\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      let c = BAD.bad_char\n      with IO\n        IO.exit(if c = 'a' then 0 else 1 end)\n      end\n    end\n\nend\n",
    );
    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(70), "expected exit 70:\n{}", all(&run));
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("error: foreign contract violated: BAD.bad_char.range"),
        "{}",
        all(&run)
    );
}

#[test]
fn g3_trusted_clause_is_not_checked() {
    let d = Dir::new("g3_trusted");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"trust-test\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/t.c\"]\n",
    );
    d.write(
        "native/t.c",
        "#include \"gardel_ffi.h\"\nuint64_t always_zero(void) { return 0; }\n",
    );
    d.write(
        "src/trust.gdl",
        r#"functions TRUST

feature {ANY}

  claimed_nonzero: U64
    foreign "C" "always_zero"
    ensure
      trusted nonzero: Result > 0
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let n = TRUST.claimed_nonzero
      with IO
        IO.exit(if n = 0 then 0 else 1 end)
      end
    end

end
"#,
    );
    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "trusted clause must not abort at runtime:\n{}", all(&run));
}

#[test]
fn g3_parallel_map_calling_pure_foreign_matches_serial() {
    let d = Dir::new("g3_par_map");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"par-ffi\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/make.c\"]\n",
    );
    d.write(
        "native/make.c",
        r#"#include "gardel_ffi.h"

gardel_bytes build_tag(uint64_t n) {
    gardel_bytes b = gardel_ffi_bytes_new(8);
    for (size_t i = 0; i < 8; i++) {
        b.data[i] = (uint8_t)((n + i) & 0xFFu);
    }
    return b;
}
"#,
    );
    d.write(
        "src/tag.gdl",
        r#"functions TAG

feature {ANY}

  make(n: U64): BYTES
    foreign "C" "build_tag"
    ensure
      eight: Result.length = 8
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  iota(n: NAT, acc: LIST[U64]): LIST[U64]
    variant
      n
    do
      if n = 0 then acc else iota(n - 1, acc.prepend(n)) end
    end

  sum_first_bytes(xs: LIST[BYTES], acc: U64): U64
    variant
      xs.length
    do
      if xs.length = 0 then
        acc
      else
        let h = xs.head
        let next = if h.length > 0 then acc +% h.at(0) else acc end
        sum_first_bytes(xs.tail, next)
      end
    end

  serial_sum(xs: LIST[U64], acc: U64): U64
    variant
      xs.length
    do
      if xs.length = 0 then acc else serial_sum(xs.tail, acc +% (xs.head & 255)) end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let empty: LIST[U64] = LIST.empty
      let nums = iota(512, empty)
      let low = LIST_OPS.map(nums, fn (x: U64): BYTES do TAG.make(x) end)
      let high = LIST_OPS.map(nums, fn (x: U64): BYTES do TAG.make(x +% 256) end)
      let got = sum_first_bytes(low, 0) +% sum_first_bytes(high, 0)
      let want = serial_sum(nums, 0) +% serial_sum(nums, 0)
      with IO
        IO.exit(if got = want then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    // The two maps are costly `let`s, so one of them is forked as an OpenMP task and its
    // shim calls (and their `gardel_ffi_bytes_new`) may run on a worker thread.
    let c_src = fs::read_to_string(d.path.join("build/main.c")).expect("read main.c");
    let task = c_src.find("#pragma omp task shared(low)").expect("the first map is forked as a task");
    let body_end = c_src[task..].find("#pragma omp taskwait").map_or(c_src.len(), |i| task + i);
    assert!(
        c_src[task..body_end].contains("LIST_OPS__map"),
        "the forked task must run the map that calls the shim:\n{}",
        &c_src[task..body_end]
    );
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "parallel map mismatch:\n{}", all(&run));
}

#[test]
fn g3_effectful_counter_gives_1_then_2() {
    let d = Dir::new("g3_counter");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"cnt\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/cnt.c\"]\n",
    );
    d.write(
        "native/cnt.c",
        r#"#include "gardel_ffi.h"

static uint64_t seq = 0;

uint64_t next_tick(void) {
    seq += 1;
    return seq;
}
"#,
    );
    d.write(
        "src/cnt.gdl",
        r#"functions CNT

feature {ANY}

  next: IO[U64]
    foreign "C" "next_tick"
    ensure
      positive: Result > 0
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- CNT.next
        b <- CNT.next
        IO.exit(if a = 1 and b = 2 then 0 else 1 end)
      end
    end

end
"#,
    );

    let build = gardelc(&d.path, &["--project", "."]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let run = run_built_exe(&d.path, "main");
    assert_eq!(run.status.code(), Some(0), "counter did not give 1 then 2:\n{}", all(&run));
}

#[test]
fn g3_shim_edit_rebuilds_and_no_foreign_c_unchanged() {
    let d = Dir::new("g3_rebuild");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"reb\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/val.c\"]\n",
    );
    d.write(
        "native/val.c",
        "#include \"gardel_ffi.h\"\nuint64_t get_val(void) { return 10; }\n",
    );
    d.write(
        "src/v.gdl",
        "functions VAL\n\nfeature {ANY}\n\n  get: U64\n    foreign \"C\" \"get_val\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      with IO\n        IO.exit(VAL.get)\n      end\n    end\n\nend\n",
    );

    let build1 = gardelc(&d.path, &["--project", "."]);
    assert!(build1.status.success(), "first build failed:\n{}", all(&build1));
    assert_eq!(run_built_exe(&d.path, "main").status.code(), Some(10));

    // Sleep briefly so the filesystem mtime ticks forward on 1-second-granularity filesystems.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    d.write(
        "native/val.c",
        "#include \"gardel_ffi.h\"\nuint64_t get_val(void) { return 20; }\n",
    );

    let build2 = gardelc(&d.path, &["--project", "."]);
    assert!(build2.status.success(), "second build failed:\n{}", all(&build2));
    assert_eq!(
        run_built_exe(&d.path, "main").status.code(),
        Some(20),
        "editing the shim must rebuild the executable"
    );

    // A program with no foreign routine emits no FFI symbols or header.
    let plain = Dir::new("g3_no_foreign");
    plain.write("Gardel.toml", "[project]\nname = \"plain\"\nversion = \"0.1.0\"\n");
    plain.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      with IO\n        IO.exit(0)\n      end\n    end\n\nend\n",
    );
    let pb = gardelc(&plain.path, &["--project", "."]);
    assert!(pb.status.success(), "plain build failed:\n{}", all(&pb));
    let c_src = fs::read_to_string(plain.path.join("build/main.c")).expect("read plain main.c");
    assert!(!c_src.contains("gardel_ffi_bytes_new"), "plain program must not emit gardel_ffi_bytes_new");
    assert!(!c_src.contains("gardel_ffi_violation"), "plain program must not emit gardel_ffi_violation");
    assert!(!plain.path.join("build/gardel_ffi.h").exists(), "plain program must not write gardel_ffi.h");
}

#[test]
fn g3_dependency_native_c_file_linked_into_client() {
    let d = Dir::new("g3_dep_native");
    d.write(
        "dep/Gardel.toml",
        "[project]\nname = \"c-dep\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/dep.c\"]\n",
    );
    d.write(
        "dep/native/dep.c",
        "#include \"gardel_ffi.h\"\nuint64_t dep_answer(uint64_t x) { return x + 7; }\n",
    );
    d.write(
        "dep/src/dep.gdl",
        "functions DEP\n\nfeature {ANY}\n\n  add_seven(x: U64): U64\n    foreign \"C\" \"dep_answer\"\n    end\n\nend\n",
    );
    d.write(
        "app/Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nc-dep = { path = \"../dep\", as = \"D\" }\n",
    );
    d.write(
        "app/src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      let y = D::DEP.add_seven(35)\n      with IO\n        IO.exit(if y = 42 then 0 else 1 end)\n      end\n    end\n\nend\n",
    );

    let app_dir = d.path.join("app");
    let build = gardelc(&app_dir, &["--project", "."]);
    assert!(build.status.success(), "client build failed:\n{}", all(&build));
    let run = run_built_exe(&app_dir, "main");
    assert_eq!(run.status.code(), Some(0), "dependency native shim failed:\n{}", all(&run));
}

#[test]
fn g3_shim_gcc_error_reports_e0401_with_shim_name() {
    let d = Dir::new("g3_shim_err");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"bad-shim\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/broken.c\"]\n",
    );
    d.write(
        "native/broken.c",
        "#include \"gardel_ffi.h\"\nuint64_t broken_fn(void) { return UNDECLARED_SYMBOL; }\n",
    );
    d.write(
        "src/broken.gdl",
        "functions BROKEN\n\nfeature {ANY}\n\n  f: U64\n    foreign \"C\" \"broken_fn\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      with IO\n        IO.exit(BROKEN.f)\n      end\n    end\n\nend\n",
    );

    let build = gardelc(&d.path, &["--project", "."]);
    let text = all(&build);
    assert!(
        !build.status.success() && text.contains("E0401") && text.contains("broken.c"),
        "gcc failure in shim must report E0401 naming broken.c:\n{text}"
    );
}

#[test]
fn g3_shim_signature_mismatch_is_e0401() {
    // `build/gardel_ffi.h` declares every foreign symbol and is included in every C file,
    // so a shim whose parameters differ from the Gardel declaration does not compile.
    let d = Dir::new("g3_sig_mismatch");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"sig\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/len.c\"]\n",
    );
    d.write(
        "native/len.c",
        "#include <stddef.h>\n#include <stdint.h>\n/* Parameters swapped: Gardel passes (data, len). */\nuint64_t text_len(size_t n, const uint8_t *p) { (void)p; return n; }\n",
    );
    d.write(
        "src/len.gdl",
        "functions LEN\n\nfeature {ANY}\n\n  of(s: STRING): U64\n    foreign \"C\" \"text_len\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        "program MAIN\n\nfeature {ANY}\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      with IO\n        IO.exit(if LEN.of(\"abc\") = 3 then 0 else 1 end)\n      end\n    end\n\nend\n",
    );
    let out = gardelc(&d.path, &["--project", "."]);
    let text = all(&out);
    assert!(
        !out.status.success() && text.contains("E0401") && text.contains("len.c") && text.contains("text_len"),
        "a shim that does not match its declaration must be refused:\n{text}"
    );
    let header = fs::read_to_string(d.path.join("build/gardel_ffi.h")).expect("read gardel_ffi.h");
    assert!(header.contains("uint64_t text_len(const uint8_t*, size_t);"), "{header}");

    // Fixed, it builds and runs, though it does not include the header itself.
    d.write(
        "native/len.c",
        "#include <stddef.h>\n#include <stdint.h>\nuint64_t text_len(const uint8_t *p, size_t n) { (void)p; return n; }\n",
    );
    let out = gardelc(&d.path, &["--project", "."]);
    assert!(out.status.success(), "the matching shim should build:\n{}", all(&out));
    assert_eq!(run_built_exe(&d.path, "main").status.code(), Some(0));
}
