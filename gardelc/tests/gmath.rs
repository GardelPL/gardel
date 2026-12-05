//! `gmath` (Phase G, task G.3b): IEEE-754 binary64 `sin`, `cos`, `exp`, `ln`, and `pow`
//! over bundled musl v1.2.5 `libm` routines. The package verifies 0/0 under `--strict`,
//! `gardelc test gmath` passes every case in `gmath/tests/cases.txt`, and a client can use
//! the compiled `ensure` clauses while unproven claims are refused.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn gmath_verifies_under_strict() {
    let cache = std::env::temp_dir().join(format!("gardelc_gmath_strict_{}", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["--project"])
        .arg(root().join("gmath"))
        .arg("--strict")
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

#[test]
fn gmath_test_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_gmath_test_{}", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("gmath"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GMATH_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

fn check_client(name: &str, source: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("gardelc_gmath_{}_{name}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("src")).expect("temporary directory");
    let path = root().join("gmath").canonicalize().expect("gmath exists");
    let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
    let manifest = format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\ngmath = {{ path = \"{path}\" }}\n",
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

#[test]
fn client_proves_declared_bounds_and_unclaimed_fact_is_refused() {
    let ok_src = r"functions CLIENT

feature {ANY}

  sin_bounded(x: F64): BOOL
    do
      let y = MATH.sin(x)
      y <= y implies (y >= -1.0 and y <= 1.0)
    ensure
      holds: Result
    end

  exp_non_negative(x: F64): BOOL
    do
      let y = MATH.exp(x)
      y <= y implies y >= 0.0
    ensure
      holds: Result
    end

end
";
    let out = check_client("ok", ok_src);
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));

    let bad_src = r"functions CLIENT

feature {ANY}

  ln_non_negative(x: F64): BOOL
    do
      let y = MATH.ln(x)
      y <= y implies y >= 0.0
    ensure
      claim: Result
    end

end
";
    let out = check_client("bad", bad_src);
    assert!(!out.status.success(), "{}", all(&out));
    assert!(
        all(&out).contains("condition `claim` failed"),
        "{}",
        all(&out)
    );
}

/// `libm.c` must compute the same bits on every target, so `gcc` may not fuse `a * b + c`
/// into one rounding where the target has FMA (every aarch64; x86-64 with `-mfma`).
#[test]
fn libm_has_no_fused_multiply_add() {
    let out_dir = std::env::temp_dir().join(format!("gardelc_gmath_fma_{}", std::process::id()));
    fs::create_dir_all(&out_dir).expect("temporary directory");
    let asm = out_dir.join("libm.s");
    let mut cmd = Command::new("gcc");
    cmd.args(["-O3", "-S"]);
    if cfg!(target_arch = "x86_64") {
        cmd.arg("-mfma");
    }
    let out = cmd
        .arg(root().join("gmath").join("native").join("libm.c"))
        .arg("-o")
        .arg(&asm)
        .output()
        .expect("gcc runs");
    assert!(out.status.success(), "{}", all(&out));
    let text = fs::read_to_string(&asm).expect("assembly");
    drop(fs::remove_dir_all(&out_dir));
    let fused = ["fmadd", "fmsub", "fnmadd", "fnmsub"];
    let lines: Vec<&str> = text.lines().filter(|l| fused.iter().any(|f| l.contains(f))).collect();
    assert!(lines.is_empty(), "fused multiply-add in libm.c:\n{}", lines.join("\n"));
}
