//! `gcli` (Task H.13): a command line's declaration, read by `CLI.parse`. The package verifies,
//! every case of `gcli/tests/cases.txt` holds in C, run by `gardelc test`, and a client reads
//! the options and positional arguments that must be given with no `OPTION`, through the
//! contracts alone, while reading one that may be left out that way is refused.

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
/// accepts every case: what is given and what is missing, `--`, the help, and the usage text.
#[test]
fn gcli_verifies_and_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_gcli_{}_cache", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("gcli"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GCLI_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

/// A client of `gcli` in a directory of its own, checked under `--strict`.
fn check(name: &str, source: &str) -> Output {
    let dir = std::env::temp_dir().join(format!("gardelc_gcli_{}_{name}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("src")).expect("temporary directory");
    let path = root().join("gcli").canonicalize().expect("gcli exists");
    let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
    let manifest = format!(
        "[project]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\ngcli = {{ path = \"{path}\" }}\n",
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

/// A declaration of one required option, one that may be left out, and a required positional
/// argument, and a reader of each.
const CLIENT: &str = r#"functions CLIENT

feature {ANY}

  cli: CLI
    do
      CLI.make("serve", "Serves a directory.")
        .required("root", "DIR", "the directory")
        .option("port", "N", "the port")
        .required_positional("name", "the site's name")
    end

  -- What must be given is read with no `OPTION`.
  given(args: SEQ[STRING]): STRING
    do
      match cli.parse(args)
        case Ok(a) then if a.get("root").byte_length > 0 then a.get("root") else a.get("name") end
        case Error(_) then ""
      end
    end

  -- What may be left out is read as an `OPTION`, and is there when it must be given.
  port(args: SEQ[STRING]): OPTION[STRING]
    do
      match cli.parse(args)
        case Ok(a) then a.value("port")
        case Error(_) then None
      end
    end

  root(args: SEQ[STRING]): OPTION[STRING]
    do
      match cli.parse(args)
        case Ok(a) then a.value("root")
        case Error(_) then Some("")
      end
    ensure
      some: Result.is_some
    end

end
"#;

/// Reading what may be left out with `get`.
const OPTIONAL_GET: &str = r#"functions CLIENT

feature {ANY}

  port(args: SEQ[STRING]): STRING
    do
      let cli = CLI.make("serve", "Serves a directory.").required("root", "DIR", "the directory").option("port", "N", "the port")
      match cli.parse(args)
        case Ok(a) then a.get("port")
        case Error(_) then ""
      end
    end

end
"#;

/// Claiming that what may be left out is always given.
const OPTIONAL_SOME: &str = r#"functions CLIENT

feature {ANY}

  port(args: SEQ[STRING]): OPTION[STRING]
    do
      let cli = CLI.make("serve", "Serves a directory.").option("port", "N", "the port")
      match cli.parse(args)
        case Ok(a) then a.value("port")
        case Error(_) then Some("")
      end
    ensure
      some: Result.is_some
    end

end
"#;

#[test]
fn a_client_reads_what_must_be_given_with_no_option() {
    let out = check("given", CLIENT);
    assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
}

#[test]
fn reading_what_may_be_left_out_as_given_is_refused() {
    let out = check("optional_get", OPTIONAL_GET);
    assert!(!out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("condition `needed` failed"), "{}", all(&out));

    let out = check("optional_some", OPTIONAL_SOME);
    assert!(!out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("condition `some` failed"), "{}", all(&out));
}
