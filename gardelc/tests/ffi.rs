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
fn effectful_foreign_call_sequenced_in_program_passes_g1_checks() {
    // Translating and verifying the call is G.2 work; G.1 only accepts its placement.
    let src = format!(
        "{COUNTER}
program MAIN

feature {{ANY}}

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
"
    );
    let out = check_single("io_call_ok", "f.gdl", &src);
    let text = all(&out);
    // TODO(G.2): the call is not yet translated for the verifier (`E0199 ...
    // undeclared function: fn_next`); once it is, assert `out.status.success()`.
    assert!(
        !text.contains("IO Boundary Violation") && !text.contains("E050"),
        "a sequenced IO foreign call in a program should pass the G.1 checks:\n{text}"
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
    let out = check_single("unit_ok", "log.gdl", ok);
    let text = all(&out);
    // TODO(G.2): the verifier's translation has no `UNIT` type yet (`E0199 ...
    // undeclared type: UNIT`); once it does, assert `out.status.success()`.
    assert!(!text.contains("E050"), "UNIT results should cross:\n{text}");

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
