//! `gardelc fmt` and `gardelc doc` (Task H.18): the repository is in the one style; `fmt`
//! rewrites a file into it and `--check` reports one that is not; `doc` writes a page for each
//! module with its comment and what a client sees of its contracts, and nothing it does not.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gardelc_fmt_doc_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(path.join("src")).expect("temporary directory");
        Self { path }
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

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The stdlib, every package and every example are formatted.
#[test]
fn the_repository_is_formatted() {
    let dirs = [
        "stdlib", "examples", "benchmarks", "tools", "gcli", "ghash", "ghttp", "gjson", "glimit", "gmath", "gparse",
        "grest", "gtest", "gtime", "gtoml", "gtrace", "gtui",
    ];
    let mut args = vec!["fmt", "--check"];
    args.extend(dirs);
    let out = gardelc(&repo(), &args);
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).trim_start().starts_with("0 of "), "{}", all(&out));
}

const MESSY: &str = "-- A counter.\nmodule   COUNTER\nrepresentation {ANY}\n n : NAT\ncreate {ANY}\n-- Starts at zero.\n    zero:COUNTER\n  do\n{ n=0 }\nensure\n  is_zero : Result.n=0\n      end\nend\n";
const TIDY: &str = "-- A counter.\nmodule COUNTER\nrepresentation {ANY}\n  n: NAT\ncreate {ANY}\n  -- Starts at zero.\n  zero: COUNTER\n    do\n      { n = 0 }\n    ensure\n      is_zero: Result.n = 0\n    end\nend\n";

#[test]
fn fmt_rewrites_a_file_and_check_reports_one() {
    let d = Dir::new("fmt");
    let file = d.path.join("src").join("counter.gdl");
    fs::write(&file, MESSY).expect("source");
    let out = gardelc(&d.path, &["fmt", "--check", "src"]);
    assert_eq!(out.status.code(), Some(1), "{}", all(&out));
    assert!(all(&out).contains("counter.gdl") && all(&out).contains("1 of 1 files not formatted"), "{}", all(&out));
    assert_eq!(fs::read_to_string(&file).expect("source"), MESSY, "--check changes nothing");
    let out = gardelc(&d.path, &["fmt", "src"]);
    assert!(out.status.success(), "{}", all(&out));
    assert_eq!(fs::read_to_string(&file).expect("source"), TIDY);
    let out = gardelc(&d.path, &["fmt", "--check", "src/counter.gdl"]);
    assert!(out.status.success() && all(&out).contains("0 of 1 files not formatted"), "{}", all(&out));
    // A file that does not parse is left as it is.
    let broken = "module BROKEN\nfeature {ANY}\n  f: NAT do 1\nend\n";
    let bad = d.path.join("src").join("broken.gdl");
    fs::write(&bad, broken).expect("source");
    let out = gardelc(&d.path, &["fmt", "src"]);
    assert_eq!(out.status.code(), Some(1), "{}", all(&out));
    assert!(all(&out).contains("broken.gdl: not formatted"), "{}", all(&out));
    assert_eq!(fs::read_to_string(&bad).expect("source"), broken);
}

const SECRET: &str = "-- A number that only grows.
module SECRET

representation {NONE}
  n: NAT

create {ANY}

  -- The first one.
  start: SECRET
    do
      { n = 0 }
    ensure
      seen: Result.value = 0
      hidden: Result.n = 0
    end

feature {ANY}

  -- Its value.
  value: NAT
    do
      Current.n
    ensure
      same: Result = Current.n
    end

  -- One more, which never overflows.
  bumped: SECRET
    require
      room: Current.value < 100
    do
      { n = Current.n + 1 }
    ensure
      more: Result.value = Current.value + 1
    end

feature {NONE}

  helper: NAT
    do
      7
    end

end
";

const TRUSTING: &str = "module TRUSTING

feature {ANY}

  -- Trusts what it says.
  sure(x: NAT): NAT
    do
      assume
        small: x < 10
      end
      x
    ensure
      bound: Result < 10
    end

end
";

#[test]
fn doc_writes_what_a_client_sees() {
    let d = Dir::new("doc");
    fs::write(d.path.join("Gardel.toml"), "[project]\nname = \"secrets\"\nversion = \"1.2.3\"\n").expect("manifest");
    fs::write(d.path.join("src").join("secret.gdl"), SECRET).expect("source");
    fs::write(d.path.join("src").join("trusting.gdl"), TRUSTING).expect("source");
    let out = gardelc(&d.path, &["doc"]);
    assert!(out.status.success() && all(&out).contains("3 pages written"), "{}", all(&out));
    let docs = d.path.join("build").join("doc");
    let front = fs::read_to_string(docs.join("index.md")).expect("front page");
    assert!(front.starts_with("# secrets 1.2.3"), "{front}");
    assert!(front.contains("[SECRET](SECRET.md): A number that only grows."), "{front}");
    assert!(front.contains("`TRUSTING.sure`, `small`, at `src/trusting.gdl:9`"), "{front}");
    let page = fs::read_to_string(docs.join("SECRET.md")).expect("module page");
    for shown in ["### `start: SECRET`", "The first one.", "seen: (Result.value = 0)", "### `bumped: SECRET`", "One more, which never overflows.", "room: (Current.value < 100)"] {
        assert!(page.contains(shown), "`{shown}` is missing:\n{page}");
    }
    // The representation, a clause about it and a private routine are not a client's.
    for hidden in ["hidden", "Result.n", "helper", "Representation", "Current.n + 1"] {
        assert!(!page.contains(hidden), "`{hidden}` is shown:\n{page}");
    }
}

/// The acceptance of H.18: a page for each module of `grest`.
#[test]
fn doc_gives_grest_a_page_for_each_module() {
    let d = Dir::new("grest");
    let out_dir = d.path.join("doc");
    let out = gardelc(&repo().join("grest"), &["doc", ".", "--out", &out_dir.to_string_lossy()]);
    assert!(out.status.success(), "{}", all(&out));
    let mut modules = Vec::new();
    let mut stack = vec![repo().join("grest").join("src")];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(dir).expect("grest sources") {
            let p = e.expect("entry").path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "gdl") {
                for line in fs::read_to_string(&p).expect("source").lines() {
                    if let Some(rest) = line.strip_prefix("module ") {
                        modules.push(rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().expect("name").to_string());
                    }
                }
            }
        }
    }
    assert!(modules.len() > 10, "{modules:?}");
    let front = fs::read_to_string(out_dir.join("index.md")).expect("front page");
    for m in &modules {
        assert!(out_dir.join(format!("{m}.md")).is_file(), "no page for `{m}`");
        assert!(front.contains(&format!("[{m}]({m}.md)")), "`{m}` is not on the front page");
    }
}
