//! G.4 (§11.7): Rust shims named in `[native].rust` are built by Cargo into one static
//! library per build and linked into the program. Every test is skipped, with a message,
//! when `cargo` cannot be started.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gardelc_rust_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(&path).expect("temporary directory");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.path.join(rel);
        fs::create_dir_all(p.parent().expect("a parent")).expect("parent directories");
        fs::write(&p, content).expect("fixture");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

fn gardelc(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gardelc"));
    cmd.current_dir(dir).args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn run(dir: &Path, stem: &str, args: &[&str]) -> Output {
    let exe = dir.join("build").join(format!("{stem}_bin{}", std::env::consts::EXE_SUFFIX));
    Command::new(&exe).current_dir(dir).args(args).output().unwrap_or_else(|e| panic!("run {}: {e}", exe.display()))
}

/// Whether `cargo` can be started; prints why a test is skipped when it cannot.
fn cargo_present(test: &str) -> bool {
    let ok = Command::new("cargo").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("{test}: skipped, `cargo` cannot be started");
    }
    ok
}

fn crate_toml(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
}

/// A Rust FNV-1a shim gives the same values as the same function in C (G.3), a second build
/// with nothing changed reuses the executable, and editing the crate rebuilds it.
#[test]
fn rust_fnv1a_matches_the_c_shim_and_rebuilds_on_edit() {
    if !cargo_present("rust_fnv1a_matches_the_c_shim_and_rebuilds_on_edit") {
        return;
    }
    let d = Dir::new("fnv");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"fnv\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/fnv.c\"]\nrust = [\"native/rfnv\"]\n",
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
    d.write("native/rfnv/Cargo.toml", &crate_toml("rfnv"));
    let rust = r#"#[no_mangle]
pub unsafe extern "C" fn rust_fnv1a_64(ptr: *const u8, len: usize) -> u64 {
    let b = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
}
"#;
    d.write("native/rfnv/src/lib.rs", rust);
    d.write(
        "src/fnv.gdl",
        r#"functions FNV

feature {ANY}

  in_c(b: BYTES): U64
    foreign "C" "c_fnv1a_64"
    end

  in_rust(b: BYTES): U64
    foreign "C" "rust_fnv1a_64"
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
      FNV.in_rust(b) = FNV.in_c(b)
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

    let build = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    assert!(all(&build).contains("Compiled native executable"), "{}", all(&build));
    assert_eq!(run(&d.path, "main", &[]).status.code(), Some(0), "the Rust and C FNV-1a differ");
    let toml = fs::read_to_string(d.path.join("build/rust/Cargo.toml")).expect("generated crate");
    assert!(toml.contains("crate-type = [\"staticlib\"]") && toml.contains("rfnv = { path = "), "{toml}");

    let again = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(all(&again).contains("Native executable up to date"), "{}", all(&again));

    // A wrong FNV in Rust: the edit rebuilds the library and the program sees it.
    d.write("native/rfnv/src/lib.rs", &rust.replace("0x100000001b3", "0x100000001b5"));
    let edited = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(all(&edited).contains("Compiled native executable"), "{}", all(&edited));
    assert_eq!(run(&d.path, "main", &[]).status.code(), Some(1), "the edited shim was not linked");
}

fn shim_crate(d: &Dir, dir: &str, name: &str, body: &str) {
    d.write(&format!("{dir}/Cargo.toml"), &crate_toml(name));
    d.write(&format!("{dir}/src/lib.rs"), body);
}

/// Two packages with a Rust crate each link into one program, through one library, and
/// both use Rust's standard library (heap, formatting).
#[test]
fn two_packages_with_rust_crates_link_into_one_program() {
    if !cargo_present("two_packages_with_rust_crates_link_into_one_program") {
        return;
    }
    let d = Dir::new("two");
    d.write(
        "dep/Gardel.toml",
        "[project]\nname = \"dep\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/depshim\"]\n",
    );
    shim_crate(
        &d,
        "dep/native/depshim",
        "depshim",
        r#"#[no_mangle]
pub extern "C" fn dep_digits(n: u64) -> u64 {
    format!("{n}").len() as u64
}
"#,
    );
    d.write(
        "dep/src/digits.gdl",
        "functions DIGITS\n\nfeature {ANY}\n\n  count(n: U64): U64\n    foreign \"C\" \"dep_digits\"\n    end\n\nend\n",
    );
    d.write(
        "app/Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\ndep = { path = \"../dep\" }\n[native]\nrust = [\"native/appshim\"]\n",
    );
    shim_crate(
        &d,
        "app/native/appshim",
        "appshim",
        r#"#[no_mangle]
pub extern "C" fn app_squares(n: u64) -> u64 {
    let v: Vec<u64> = (1..=n).map(|i| i * i).collect();
    v.iter().sum()
}
"#,
    );
    d.write(
        "app/src/squares.gdl",
        "functions SQUARES\n\nfeature {ANY}\n\n  sum_to(n: U64): U64\n    foreign \"C\" \"app_squares\"\n    end\n\nend\n",
    );
    d.write(
        "app/src/main.gdl",
        r"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let ok = DEP::DIGITS.count(12345) = 5 and SQUARES.sum_to(3) = 14
      with IO
        IO.exit(if ok then 0 else 1 end)
      end
    end

end
",
    );
    let app = d.path.join("app");
    let build = gardelc(&app, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    assert_eq!(run(&app, "main", &[]).status.code(), Some(0), "the two shims gave wrong values");
    let toml = fs::read_to_string(app.join("build/rust/Cargo.toml")).expect("generated crate");
    assert!(toml.contains("depshim = { path = ") && toml.contains("appshim = { path = "), "{toml}");
    let archives: Vec<_> = fs::read_dir(app.join("build/rust"))
        .expect("build/rust")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "a"))
        .collect();
    assert!(archives.is_empty(), "the library belongs in build/rust/target");

    // Two crates of one name in a build are refused.
    d.write("dep/native/depshim/Cargo.toml", &crate_toml("appshim"));
    let clash = gardelc(&app, &["--project", ".", "--strict"], &[]);
    assert!(!clash.status.success(), "{}", all(&clash));
    assert!(all(&clash).contains("E0402") && all(&clash).contains("both named `appshim`"), "{}", all(&clash));
}

/// A panic caught by the shim becomes an error status; one that reaches the `extern "C"`
/// boundary ends the process there and never unwinds into C.
#[test]
fn rust_panics_are_caught_or_abort_at_the_boundary() {
    if !cargo_present("rust_panics_are_caught_or_abort_at_the_boundary") {
        return;
    }
    let d = Dir::new("panic");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/pan\"]\n",
    );
    shim_crate(
        &d,
        "native/pan",
        "pan",
        r#"use std::panic::{catch_unwind, AssertUnwindSafe};

fn times_ten(n: u64) -> u64 {
    if n > 2 {
        panic!("too big: {n}")
    }
    n * 10
}

/// Guarded: a panic becomes status 99.
#[no_mangle]
pub unsafe extern "C" fn pan_checked(n: u64, out: *mut u64) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| times_ten(n))) {
        Ok(v) => {
            unsafe { *out = v };
            0
        }
        Err(_) => 99,
    }
}

/// Not guarded: a panic must stop at the boundary.
#[no_mangle]
pub extern "C" fn pan_bare(n: u64) -> u64 {
    times_ten(n)
}
"#,
    );
    d.write(
        "src/pan.gdl",
        r#"functions PAN

feature {ANY}

  checked(n: U64): IO[RESULT[IO_ERROR, U64]]
    foreign "C" "pan_checked"
    end

  bare(n: U64): U64
    foreign "C" "pan_bare"
    end

end
"#,
    );
    d.write(
        "src/main.gdl",
        r"program MAIN

feature {ANY}

  is_ok(r: RESULT[IO_ERROR, U64], want: U64): BOOL
    do
      match r
        case Ok(v) then v = want
        case Error(_) then False
      end
    end

  is_error(r: RESULT[IO_ERROR, U64], want: I64): BOOL
    do
      match r
        case Ok(_) then False
        case Error(e) then
          match e
            case OsError(code) then code = want
            case _ then False
          end
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let far = if args.length > 0 then PAN.bare(5) else PAN.bare(1) end
      with IO
        r1 <- PAN.checked(1)
        r2 <- PAN.checked(5)
        IO.exit(if is_ok(r1, 10) and is_error(r2, 99) and far = 10 then 0 else 1 end)
      end
    end

end
",
    );
    let build = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let caught = run(&d.path, "main", &[]);
    assert_eq!(caught.status.code(), Some(0), "a caught panic must be Error(OsError(99)):\n{}", all(&caught));
    assert!(all(&caught).contains("too big: 5"), "Rust reports the caught panic:\n{}", all(&caught));

    let escaped = run(&d.path, "main", &["bare"]);
    assert!(!escaped.status.success() && escaped.status.code() != Some(1), "{:?}\n{}", escaped.status, all(&escaped));
    assert!(all(&escaped).contains("abort"), "a panic at the boundary aborts:\n{}", all(&escaped));
}

/// A native service written in Rust answers `NativeReply` (G.6b), and a panic it catches is a
/// failed reply.
#[test]
fn a_rust_native_service_answers() {
    if !cargo_present("a_rust_native_service_answers") {
        return;
    }
    let d = Dir::new("service");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/upper\"]\n\n[native.services]\nupper = \"rust_upper\"\n",
    );
    shim_crate(
        &d,
        "native/upper",
        "upper",
        r#"use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[repr(C)]
pub struct GardelBytes {
    data: *mut u8,
    len: usize,
    owner: *mut c_void,
}

extern "C" {
    fn gardel_ffi_bytes_new(len: usize) -> GardelBytes;
}

/// Answers the request in upper case; a request of `boom` panics, which is caught.
#[no_mangle]
pub unsafe extern "C" fn rust_upper(request: *const u8, len: usize, reply: *mut GardelBytes) -> i32 {
    let input = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(request, len) } };
    let upper = match catch_unwind(AssertUnwindSafe(|| {
        assert!(input != b"boom", "boom");
        input.to_ascii_uppercase()
    })) {
        Ok(v) => v,
        Err(_) => return 99,
    };
    unsafe {
        let out = gardel_ffi_bytes_new(upper.len());
        if !upper.is_empty() {
            std::ptr::copy_nonoverlapping(upper.as_ptr(), out.data, upper.len());
        }
        *reply = out;
    }
    0
}
"#,
    );
    d.write(
        "src/app.gdl",
        r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(
        0,
        LIST.empty
          .prepend(Native(2, "upper", "boom".to_utf8))
          .prepend(Native(1, "upper", "hello".to_utf8))
      )
    end

  step(got: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case NativeReply(tag, res) then
          let line = match res
            case Ok(bs) then
              match STRING.from_utf8(bs)
                case Ok(s) then
                  if s.byte_length <= 1000 then NUMBER_TEXT.nat_to_text(tag).concat("=").concat(s) else "too_long" end
                case Error(_) then "bad_utf8"
              end
            case Error(err) then
              match err
                case OsError(code) then NUMBER_TEXT.nat_to_text(tag).concat(":err:").concat(NUMBER_TEXT.i64_to_text(code))
                case _ then "other_err"
              end
          end
          let next = if got < 1000 then got + 1 else got end
          if next >= 2 then
            Stop(0, LIST.empty.prepend(Print(line)))
          else
            Continue(next, LIST.empty.prepend(Print(line)))
          end
        case _ then Continue(got, LIST.empty)
      end
    end

end
"#,
    );
    let build = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let out = run(&d.path, "app", &[]);
    assert!(out.status.success(), "{}", all(&out));
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(stdout, "1=HELLO\n2:err:99\n");
}

/// A Rust target that is not installed stops the build with `E0402` and the command to run.
#[test]
fn a_missing_rust_target_says_how_to_add_it() {
    if !cargo_present("a_missing_rust_target_says_how_to_add_it") {
        return;
    }
    let d = Dir::new("target");
    d.write("Gardel.toml", "[project]\nname = \"t\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/s\"]\n");
    shim_crate(&d, "native/s", "s", "#[no_mangle]\npub extern \"C\" fn s_one() -> u64 { 1 }\n");
    d.write("src/one.gdl", "functions ONE\n\nfeature {ANY}\n\n  one: U64\n    foreign \"C\" \"s_one\"\n    end\n\nend\n");
    d.write(
        "src/main.gdl",
        r"program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        IO.exit(if ONE.one = 1 then 0 else 1 end)
      end
    end

end
",
    );
    let target = "riscv64gc-unknown-none-elf";
    let out = gardelc(&d.path, &["--project", "."], &[("GARDEL_RUST_TARGET", target)]);
    assert!(!out.status.success(), "{}", all(&out));
    let text = all(&out);
    assert!(text.contains("E0402: rust_build_failed"), "{text}");
    assert!(text.contains(&format!("run `rustup target add {target}`")), "{text}");
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the repository").to_path_buf()
}

/// G.5's acceptance: with the bindings `gardelc ffi-bindings` writes, changing a parameter
/// type in the `.gdl` without changing the shim fails `cargo build` with a type error, and
/// `gardel-ffi`'s `guard` turns a panic into `PANICKED` (70) with `BytesOut` as the result.
#[test]
fn bindings_catch_a_changed_signature_and_guard_catches_a_panic() {
    if !cargo_present("bindings_catch_a_changed_signature_and_guard_catches_a_panic") {
        return;
    }
    let d = Dir::new("bindings");
    let ffi = repo().join("tools/gardel-ffi").to_string_lossy().replace('\\', "/");
    d.write("Gardel.toml", "[project]\nname = \"b\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/b\"]\n");
    d.write(
        "native/b/Cargo.toml",
        &format!("{}\n[dependencies]\ngardel-ffi = {{ path = \"{ffi}\" }}\n", crate_toml("bshim")),
    );
    d.write(
        "native/b/src/lib.rs",
        r#"use gardel_ffi::{gardel_bytes, guard, BytesIn, BytesOut, Status};

mod gardel_ops;

#[no_mangle]
pub extern "C" fn ops_twice(n: u64) -> u64 {
    n.wrapping_mul(2)
}

/// Upper case of `text`; panics on `boom`, which `guard` reports as `PANICKED`.
#[no_mangle]
pub unsafe extern "C" fn ops_upper(ptr: *const u8, len: usize, out: *mut gardel_bytes) -> Status {
    let text = unsafe { BytesIn::new(ptr, len) };
    guard(|| {
        assert!(text.as_slice() != b"boom", "boom");
        let upper = BytesOut::from_slice(&text.to_ascii_uppercase());
        unsafe { *out = upper.into_raw() };
        Ok(())
    })
}
"#,
    );
    let ops = |twice_param: &str| {
        format!(
            "functions OPS\n\nfeature {{ANY}}\n\n  twice(n: {twice_param}): U64\n    foreign \"C\" \"ops_twice\"\n    end\n\n  upper(text: STRING): IO[RESULT[IO_ERROR, BYTES]]\n    foreign \"C\" \"ops_upper\"\n    end\n\nend\n"
        )
    };
    d.write("src/ops.gdl", &ops("U64"));
    d.write(
        "src/main.gdl",
        r#"program MAIN

feature {ANY}

  upper_is(r: RESULT[IO_ERROR, BYTES], want: STRING): BOOL
    do
      match r
        case Ok(b) then b.equals(want.to_utf8)
        case Error(_) then False
      end
    end

  failed_with(r: RESULT[IO_ERROR, BYTES], want: I64): BOOL
    do
      match r
        case Ok(_) then False
        case Error(e) then
          match e
            case OsError(code) then code = want
            case _ then False
          end
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let twice_ok = OPS.twice(21) = 42
      with IO
        r1 <- OPS.upper("hello")
        r2 <- OPS.upper("boom")
        IO.exit(if twice_ok and upper_is(r1, "HELLO") and failed_with(r2, 70) then 0 else 1 end)
      end
    end

end
"#,
    );
    let written = gardelc(&d.path, &["ffi-bindings", "OPS"], &[]);
    assert!(written.status.success(), "{}", all(&written));
    let bindings = fs::read_to_string(d.path.join("native/b/src/gardel_ops.rs")).expect("bindings");
    assert!(bindings.contains("const _: unsafe extern \"C\" fn(u64) -> u64 = crate::ops_twice;"), "{bindings}");
    assert!(
        bindings.contains("const _: unsafe extern \"C\" fn(*const u8, usize, *mut gardel_ffi::gardel_bytes) -> i32 = crate::ops_upper;"),
        "{bindings}"
    );

    let build = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let out = run(&d.path, "main", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", all(&out));
    assert!(all(&out).contains("boom"), "the caught panic is reported:\n{}", all(&out));

    // The Gardel side changes, the shim does not: the build refreshes the bindings and Cargo
    // refuses the shim.
    d.write("src/ops.gdl", &ops("I64"));
    let changed = gardelc(&d.path, &["--project", "."], &[]);
    assert!(!changed.status.success(), "{}", all(&changed));
    let text = all(&changed);
    assert!(text.contains("E0402: rust_build_failed") && text.contains("mismatched types"), "{text}");
    assert!(
        fs::read_to_string(d.path.join("native/b/src/gardel_ops.rs")).expect("bindings").contains("fn(i64) -> u64"),
        "the build did not refresh the bindings"
    );
}

/// `examples/ffi_hash`: the `HASH` module over a shim using the `sha2` crate verifies 0/0
/// and gives the SHA-256 of known inputs. Its first build fetches `sha2` from crates.io.
#[test]
fn ffi_hash_example_gives_known_digests() {
    if !cargo_present("ffi_hash_example_gives_known_digests") {
        return;
    }
    let dir = repo().join("examples/ffi_hash");
    let build = gardelc(&dir, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    assert!(all(&build).contains("0 errors, 0 warnings"), "{}", all(&build));
    let exe = dir.join("build").join(format!("ffi_hash_bin{}", std::env::consts::EXE_SUFFIX));
    for (line, digest) in [
        ("abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        ("", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ] {
        let mut child = Command::new(&exe)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("ffi_hash runs");
        std::io::Write::write_all(&mut child.stdin.take().expect("stdin"), format!("{line}\n").as_bytes())
            .expect("write a line");
        let out = child.wait_with_output().expect("ffi_hash ends");
        assert_eq!(out.status.code(), Some(0), "{line:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), digest, "{line:?}");
    }

    // The trust report lists the crate, and the crates.io crates the build resolved (R8).
    let report = gardelc(&dir, &["--trust-report"], &[]);
    let text = String::from_utf8_lossy(&report.stdout).to_string();
    assert!(text.contains("  Rust crates: native/hash (ffi_hash_shim)\n"), "{text}");
    assert!(text.contains("Rust dependencies, from crates.io (build/rust/Cargo.lock): ") && text.contains("sha2 0.10."), "{text}");
    assert!(text.contains(", 0 C files, 1 Rust crate, 0 libraries,"), "{text}");
}

/// The shim of `a_rust_handle_closes_and_is_released_once`: a running total behind a handle.
const TOTAL_SHIM: &str = r#"use gardel_ffi::{guard, Handle, Status};
use std::ffi::c_void;

mod gardel_totals;

/// A running total, dropped by `close` or by the release.
struct Total(u64);

impl Drop for Total {
    fn drop(&mut self) {
        eprintln!("total dropped at {}", self.0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn total_open(out: *mut *mut c_void) -> Status {
    guard(|| {
        unsafe { *out = Handle::new(Total(0)) };
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn total_add(h: *mut c_void, n: u64, out: *mut u64) -> Status {
    guard(|| {
        let sum = unsafe { Handle::<Total>::with(h, |t| { t.0 += n; Ok(t.0) }) }?;
        unsafe { *out = sum };
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn total_close(h: *mut c_void) {
    unsafe { Handle::<Total>::close(h) }
}

#[no_mangle]
pub unsafe extern "C" fn total_release(h: *mut c_void) {
    eprintln!("total released");
    unsafe { Handle::<Total>::release(h) }
}
"#;

/// G.6: a handle whose value is a Rust `Handle<T>`: a call through it after `close` gives
/// `CLOSED` (71), `close` twice is allowed, the release runs once, and the bindings check the
/// release symbol and the handle's `void *` parameters.
#[test]
fn a_rust_handle_closes_and_is_released_once() {
    if !cargo_present("a_rust_handle_closes_and_is_released_once") {
        return;
    }
    let d = Dir::new("handle");
    let ffi = repo().join("tools/gardel-ffi").to_string_lossy().replace('\\', "/");
    d.write("Gardel.toml", "[project]\nname = \"h\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/total\"]\n");
    d.write(
        "native/total/Cargo.toml",
        &format!("{}\n[dependencies]\ngardel-ffi = {{ path = \"{ffi}\" }}\n", crate_toml("total_shim")),
    );
    d.write("native/total/src/lib.rs", TOTAL_SHIM);
    d.write("src/total.gdl", "module TOTAL\n\nrepresentation {NONE}\n  foreign handle \"total_release\"\n\nend\n");
    d.write(
        "src/totals.gdl",
        "functions TOTALS\n\nfeature {ANY}\n\n  open: IO[RESULT[IO_ERROR, TOTAL]]\n    foreign \"C\" \"total_open\"\n    end\n\n  add(t: TOTAL, n: U64): IO[RESULT[IO_ERROR, U64]]\n    foreign \"C\" \"total_add\"\n    end\n\n  close(t: TOTAL): IO[UNIT]\n    foreign \"C\" \"total_close\"\n    end\n\nend\n",
    );
    d.write(
        "src/main.gdl",
        r"program MAIN

feature {ANY}

  is(r: RESULT[IO_ERROR, U64], want: U64): BOOL
    do
      match r
        case Ok(n) then n = want
        case Error(_) then False
      end
    end

  closed(r: RESULT[IO_ERROR, U64]): BOOL
    do
      match r
        case Ok(_) then False
        case Error(e) then
          match e
            case OsError(code) then code = 71
            case _ then False
          end
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        opened <- TOTALS.open
        match opened
          case Ok(t) then
            with IO
              a <- TOTALS.add(t, 5)
              b <- TOTALS.add(t, 7)
              TOTALS.close(t)
              TOTALS.close(t)
              c <- TOTALS.add(t, 1)
              IO.exit(if is(a, 5) and is(b, 12) and closed(c) then 0 else 1 end)
            end
          case Error(_) then
            IO.exit(2)
        end
      end
    end

end
",
    );
    let written = gardelc(&d.path, &["ffi-bindings", "TOTALS"], &[]);
    assert!(written.status.success(), "{}", all(&written));
    let bindings = fs::read_to_string(d.path.join("native/total/src/gardel_totals.rs")).expect("bindings");
    for line in [
        "const _: unsafe extern \"C\" fn(*mut *mut ::std::ffi::c_void) -> i32 = crate::total_open;",
        "const _: unsafe extern \"C\" fn(*mut ::std::ffi::c_void, u64, *mut u64) -> i32 = crate::total_add;",
        "const _: unsafe extern \"C\" fn(*mut ::std::ffi::c_void) = crate::total_release;",
    ] {
        assert!(bindings.contains(line), "{line} in:\n{bindings}");
    }

    let build = gardelc(&d.path, &["--project", ".", "--strict"], &[]);
    assert!(build.status.success(), "build failed:\n{}", all(&build));
    let out = run(&d.path, "main", &[]);
    let stderr = String::from_utf8_lossy(&out.stderr).replace('\r', "");
    assert_eq!(out.status.code(), Some(0), "{}", all(&out));
    // `close` drops the value; the release at exit frees what is left, once.
    assert_eq!(stderr, "total dropped at 12\ntotal released\n");

    // `GARDEL_RUST_PROFILE=dev` builds the same shims with Cargo's `dev` profile; any other
    // value is refused.
    let dev = gardelc(&d.path, &["--project", "."], &[("GARDEL_RUST_PROFILE", "dev")]);
    assert!(dev.status.success(), "dev build failed:\n{}", all(&dev));
    let target = d.path.join("build/rust/target");
    let debug_lib = ["x86_64-pc-windows-gnu/debug", "debug"]
        .iter()
        .any(|sub| target.join(sub).join("libgardel_rust_shims.a").is_file());
    assert!(debug_lib, "no dev-profile library under {}", target.display());
    let out = run(&d.path, "main", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", all(&out));
    let bad = gardelc(&d.path, &["--project", "."], &[("GARDEL_RUST_PROFILE", "fast")]);
    let text = all(&bad);
    assert!(!bad.status.success() && text.contains("E0402") && text.contains("`GARDEL_RUST_PROFILE` is `fast`"), "{text}");
}
