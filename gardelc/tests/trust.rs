//! G.7 (§11.7): `gardelc --trust-report` lists the foreign code and the `trusted` clauses of
//! a package and of its dependencies, and `gardelc doc` puts the same list on the front page.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gardelc_trust_{}_{name}", std::process::id()));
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

fn gardelc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gardelc")).current_dir(dir).args(args).output().expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// `gmath`'s report lists exactly its five symbols, all pure, and its one C file.
#[test]
fn gmath_report_lists_exactly_its_symbols() {
    let out = gardelc(&root(), &["--trust-report", "gmath"]);
    assert!(out.status.success(), "{}", all(&out));
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut symbols: Vec<&str> =
        text.lines().filter_map(|l| l.split('"').nth(1)).filter(|s| s.starts_with("gmath_")).collect();
    symbols.sort_unstable();
    assert_eq!(symbols, ["gmath_cos", "gmath_exp", "gmath_log", "gmath_pow", "gmath_sin"], "{text}");
    assert!(text.contains("  C files: native/libm.c\n"), "{text}");
    assert!(text.contains("  MATH.sin(x: F64): F64  pure  \"gmath_sin\"  src/math.gdl:10\n"), "{text}");
    assert!(
        text.contains(
            "5 foreign routines (5 pure, 0 effectful), 0 native services, 0 trusted clauses, 1 C file, 0 libraries, in 1 of 1 package."
        ),
        "{text}"
    );
}

/// A package with no foreign code says so.
#[test]
fn a_package_without_foreign_code_has_nothing_to_trust() {
    let out = gardelc(&root(), &["--trust-report", "--project", "ghash"]);
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("None: neither the package nor its dependencies have foreign code."), "{}", all(&out));
}

const DEVICE: &str = r#"functions DEVICE

feature {ANY}

  -- A checksum computed in C.
  checksum(b: BYTES): U64
    foreign "C" "dev_checksum"
    ensure
      small: Result < 100
    end

  tick: IO[U64]
    foreign "C" "dev_tick"
    end

end
"#;

fn client(name: &str, device: &str) -> Dir {
    let d = Dir::new(name);
    d.write(
        "dev/Gardel.toml",
        "[project]\nname = \"dev\"\nversion = \"0.2.0\"\n\n[native]\nc = [\"native/dev.c\"]\nlink = [\"m\"]\n",
    );
    d.write("dev/native/dev.c", "/* not compiled by the report */\n");
    d.write("dev/src/device.gdl", device);
    d.write("app/Gardel.toml", "[project]\nname = \"app\"\nversion = \"1.0.0\"\n\n[dependencies]\ndev = { path = \"../dev\" }\n");
    d.write("app/src/app.gdl", "functions APP\n\nfeature {ANY}\n\n  one: NAT\n    do\n      1\n    end\n\nend\n");
    d
}

/// The report of a client covers its dependency, and a `trusted` clause added to the
/// dependency appears in it.
#[test]
fn a_dependency_and_its_trusted_clause_are_reported() {
    let d = client("dep", DEVICE);
    let out = gardelc(&d.path.join("app"), &["--trust-report"]);
    assert!(out.status.success(), "{}", all(&out));
    let before = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(before.starts_with("Trust report for app 1.0.0"), "{before}");
    assert!(before.contains("\ndev 0.2.0\n  C files: native/dev.c\n  libraries: m\n"), "{before}");
    assert!(before.contains("  DEVICE.checksum(b: BYTES): U64  pure  \"dev_checksum\"  src/device.gdl:7\n"), "{before}");
    assert!(before.contains("  DEVICE.tick: IO[U64]  effectful  \"dev_tick\"  src/device.gdl:13\n"), "{before}");
    assert!(!before.contains("trusted small"), "{before}");
    assert!(before.contains("2 foreign routines (1 pure, 1 effectful), 0 native services, 0 trusted clauses, 1 C file, 1 library, in 1 of 2 packages."), "{before}");

    d.write("dev/src/device.gdl", &DEVICE.replace("      small:", "      trusted small:"));
    let out = gardelc(&d.path.join("app"), &["--trust-report"]);
    assert!(out.status.success(), "{}", all(&out));
    let after = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(after.contains("\"dev_checksum\"  src/device.gdl:7\n    trusted small: (Result < 100)\n"), "{after}");
    assert!(after.contains(", 1 trusted clause, "), "{after}");

    let out = gardelc(&d.path.join("app"), &["--trust-report", "--json-diagnostics"]);
    assert!(out.status.success(), "{}", all(&out));
    let json = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(json.starts_with("{\"packages\": [{\"name\": \"dev\", \"version\": \"0.2.0\", \"c\": [\"native/dev.c\"], \"link\": [\"m\"]"), "{json}");
    assert!(json.contains("{\"label\": \"small\", \"clause\": \"(Result < 100)\"}"), "{json}");
    assert!(json.contains("\"symbol\": \"dev_tick\", \"kind\": \"effectful\""), "{json}");
    assert!(json.contains("{\"name\": \"app\", \"version\": \"1.0.0\", \"c\": [], \"link\": [], \"services\": [], \"rust\": [], \"handles\": [], \"foreign\": [], \"exports\": []}"), "{json}");
}

/// `gardelc doc` lists the same on the front page, and a routine's page shows its `foreign`
/// clause and which of its clauses are `trusted`.
#[test]
fn doc_shows_the_trusted_code() {
    let d = client("doc", &DEVICE.replace("      small:", "      trusted small:"));
    let out_dir = d.path.join("doc");
    let out = gardelc(&d.path.join("dev"), &["doc", ".", "--out", &out_dir.to_string_lossy()]);
    assert!(out.status.success(), "{}", all(&out));
    let front = fs::read_to_string(out_dir.join("index.md")).expect("front page");
    assert!(front.contains("## Trusted code"), "{front}");
    assert!(front.contains("- `DEVICE.checksum(b: BYTES): U64`, pure, C symbol `dev_checksum`, at `src/device.gdl:7`\n  - trusted `small: (Result < 100)`\n"), "{front}");
    let page = fs::read_to_string(out_dir.join("DEVICE.md")).expect("module page");
    assert!(page.contains("foreign \"C\" \"dev_checksum\"\nensure\n  trusted small: (Result < 100)\n"), "{page}");

    let out = gardelc(&root(), &["doc", "ghash", "--out", &d.path.join("ghash_doc").to_string_lossy()]);
    assert!(out.status.success(), "{}", all(&out));
    let front = fs::read_to_string(d.path.join("ghash_doc").join("index.md")).expect("front page");
    assert!(front.contains("None: neither the package nor its dependencies have foreign code."), "{front}");
}

/// The report reads the sources only, so a verifying flag does not go with it.
#[test]
fn the_report_refuses_other_flags() {
    let out = gardelc(&root(), &["--trust-report", "gmath", "--strict"]);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("`--strict` does not go with --trust-report"), "{}", all(&out));
}

/// G.6b: `[native.services]` declared by a package or its dependency appear in the text
/// report, JSON report, and `gardelc doc` front page.
#[test]
fn native_services_are_reported_in_text_json_and_doc() {
    let d = Dir::new("svc");
    d.write(
        "svc-dep/Gardel.toml",
        "[project]\nname = \"svc-dep\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/echo.c\"]\n\n[native.services]\necho = \"gecho_service\"\n",
    );
    d.write("svc-dep/native/echo.c", "/* not compiled by the report */\n");
    d.write(
        "svc-dep/src/echo_cmd.gdl",
        "functions ECHO_CMD\n\nfeature {ANY}\n\n  ping(tag: NAT): COMMAND\n    do\n      Native(tag, \"echo\", BYTES.empty)\n    end\n\nend\n",
    );
    d.write(
        "app/Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"1.0.0\"\n\n[dependencies]\n\"svc-dep\" = { path = \"../svc-dep\" }\n",
    );
    d.write(
        "app/src/app.gdl",
        "functions APP\n\nfeature {ANY}\n\n  one: NAT\n    do\n      1\n    end\n\nend\n",
    );

    let out = gardelc(&d.path.join("app"), &["--trust-report"]);
    assert!(out.status.success(), "{}", all(&out));
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains("  service echo  \"gecho_service\"  Gardel.toml:9\n"), "{text}");
    assert!(
        text.contains("0 foreign routines (0 pure, 0 effectful), 1 native service, 0 trusted clauses, 1 C file, 0 libraries, in 1 of 2 packages."),
        "{text}"
    );

    let out = gardelc(&d.path.join("app"), &["--trust-report", "--json-diagnostics"]);
    assert!(out.status.success(), "{}", all(&out));
    let json = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        json.contains("\"services\": [{\"name\": \"echo\", \"symbol\": \"gecho_service\", \"line\": 9}]"),
        "{json}"
    );

    let doc_dir = d.path.join("doc");
    let out = gardelc(&d.path.join("app"), &["doc", ".", "--out", &doc_dir.to_string_lossy()]);
    assert!(out.status.success(), "{}", all(&out));
    let front = fs::read_to_string(doc_dir.join("index.md")).expect("front page");
    assert!(
        front.contains("- Native service `echo`, C symbol `gecho_service`, at `Gardel.toml:9`"),
        "{front}"
    );
}

/// A Rust crate in `[native].rust` is listed; before a build has resolved its dependencies,
/// the report says so (G.4, R8).
#[test]
fn rust_crates_are_reported_before_a_build() {
    let d = Dir::new("rust");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"r\"\nversion = \"0.1.0\"\n\n[native]\nrust = [\"native/shim\"]\n",
    );
    d.write("native/shim/Cargo.toml", "[package]\nname = \"r_shim\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    d.write("src/r.gdl", "functions R\n\nfeature {ANY}\n\n  one: U64\n    foreign \"C\" \"r_one\"\n    end\n\nend\n");
    let out = gardelc(&d.path, &["--trust-report"]);
    assert!(out.status.success(), "{}", all(&out));
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains("  Rust crates: native/shim (r_shim)\n"), "{text}");
    assert!(text.contains("Rust dependencies: not resolved yet; a build writes them to build/rust/Cargo.lock."), "{text}");
    assert!(text.contains("0 C files, 1 Rust crate, 0 libraries, in 1 of 1 package."), "{text}");
    let out = gardelc(&d.path, &["--trust-report", "--json-diagnostics"]);
    let json = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(json.contains("\"rust\": [{\"path\": \"native/shim\", \"crate\": \"r_shim\"}]"), "{json}");
    assert!(json.trim_end().ends_with("\"rust_dependencies\": null}"), "{json}");
}
