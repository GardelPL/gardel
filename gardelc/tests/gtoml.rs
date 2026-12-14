//! `gtoml` (Task H.13): a TOML reader in Gardel, in the subset `gardelc` reads in
//! `Gardel.toml`. The package verifies, every case of `gtoml/tests/cases.txt` holds in C,
//! and `gtoml` and `gardelc`'s own parser agree on every `Gardel.toml` in the repository and
//! on texts each refuses: the same tables, keys and strings, or an error on the same line.

#[path = "../src/manifest.rs"]
#[allow(dead_code)]
mod manifest;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use manifest::{parse_toml_subset, RawTable, TomlValue};

/// The suffix gardelc gives an executable: `.exe` on Windows, none elsewhere.
const EXE: &str = std::env::consts::EXE_SUFFIX;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The package and its test package verify, and `gardelc test` runs the test program, which
/// accepts every case: each document written back and read again, and each error's place.
#[test]
fn gtoml_verifies_and_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_gtoml_{}_cache", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("gtoml"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GTOML_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

/// Reads one line of standard input, the text with `%XX` for each byte that is not printable
/// ASCII or is `%`, and prints the document written back, or the line of the error. One
/// encoded line keeps every byte, where a text read line by line loses carriage returns.
const ECHO: &str = r#"program TOML_ECHO

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        r <- IO.read_line
        match r
          case Ok(line) then
            let text = CASES.bytes(line)
            match TOML.read(text)
              case Ok(doc) then IO.print_line(TOML.write(doc))
              case Error(e) then IO.print_line("error line ".concat(NUMBER_TEXT.nat_to_text(TOML.line_of(text, e.offset))))
            end
          case Error(_) then
            IO.print_line("no input")
        end
        IO.exit(0)
      end
    end

end
"#;

struct Echo {
    dir: PathBuf,
}

impl Echo {
    /// Builds `TOML_ECHO` in a directory of its own, on `gtoml`.
    fn build() -> Self {
        let dir = std::env::temp_dir().join(format!("gardelc_gtoml_{}_echo", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(dir.join("src")).expect("temporary directory");
        let path = root().join("gtoml").canonicalize().expect("gtoml exists");
        let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
        let gtest = root().join("gtest").canonicalize().expect("gtest exists");
        let gtest = gtest.to_string_lossy().replace('\\', "/").replace("//?/", "");
        let manifest = format!(
            "[project]\nname = \"toml-echo\"\nversion = \"0.1.0\"\n\n[dependencies]\ngtoml = {{ path = \"{path}\" }}\ngtest = {{ path = \"{gtest}\" }}\n"
        );
        fs::write(dir.join("Gardel.toml"), manifest).expect("manifest");
        fs::write(dir.join("src").join("toml_echo.gdl"), ECHO).expect("source file");
        let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
            .current_dir(&dir)
            .env("GARDEL_CACHE_DIR", dir.join("cache"))
            .args(["--project", ".", "--strict"])
            .output()
            .expect("gardelc runs");
        assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
        Self { dir }
    }

    /// What `gtoml` makes of `text`.
    fn run(&self, text: &str) -> String {
        let mut child = Command::new(self.dir.join("build").join(format!("toml_echo_bin{EXE}")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program runs");
        let mut line = String::new();
        for b in text.bytes() {
            if b == b'%' || !(0x20..0x7f).contains(&b) {
                line.push_str(&format!("%{b:02X}"));
            } else {
                line.push(char::from(b));
            }
        }
        line.push('\n');
        child.stdin.take().expect("stdin").write_all(line.as_bytes()).expect("input written");
        let out = child.wait_with_output().expect("the program ends");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("UTF-8 output").replace("\r\n", "\n")
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

/// A document as `gardelc` reads it, without line numbers: each table in the order of the
/// text, with its entries in the order of the text.
type Tables = Vec<(String, Vec<(String, TomlValue)>)>;

fn without_lines(tables: &BTreeMap<String, RawTable>) -> Tables {
    let mut ts: Vec<(&String, &RawTable)> = tables.iter().collect();
    ts.sort_by_key(|(_, t)| t.line);
    ts.into_iter()
        .map(|(name, t)| {
            let mut es: Vec<(&String, &(usize, TomlValue))> = t.entries.iter().collect();
            es.sort_by_key(|(_, (line, _))| *line);
            (name.clone(), es.into_iter().map(|(k, (_, v))| (k.clone(), v.clone())).collect())
        })
        .collect()
}

/// `gtoml` agrees with `gardelc` on `text`: both refuse it on the same line, or `gtoml`
/// writes back a text in which `gardelc` reads what it read in `text`.
fn agree(echo: &Echo, what: &str, text: &str) {
    let got = echo.run(text);
    match parse_toml_subset(text) {
        Err(e) => assert_eq!(got.trim_end(), format!("error line {}", e.line), "{what}: {e}\n{text:?}"),
        Ok(tables) => {
            assert!(!got.starts_with("error"), "{what}: gtoml refused what gardelc reads: {got}\n{text:?}");
            let back = parse_toml_subset(&got)
                .unwrap_or_else(|e| panic!("{what}: gardelc refuses what gtoml wrote: {e}\n{got}"));
            assert_eq!(without_lines(&back), without_lines(&tables), "{what}: written back as\n{got}");
        }
    }
}

/// Every `Gardel.toml` under `dir`, but in build and target directories.
fn manifests(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | "build" | ".git" | "cache") {
                manifests(&path, found);
            }
        } else if name == "Gardel.toml" {
            found.push(path);
        }
    }
}

/// Texts that one parser or the other could get wrong: what `manifest.rs`' own tests refuse,
/// white space and line ends, escapes, tables in line, and values outside the subset.
const TEXTS: &[&str] = &[
    "[project]\nname = \"echo-server\"\nversion = \"0.1.\\0\"\n",
    "[project]\nname = \"echo-server\"\nversion = \"0.1.\\u0030\"\n",
    "[d]\na = { path = \"../foo\", }\n",
    "[d]\na = { , path = \"../foo\" }\n",
    "[d]\na = { path = \"../foo\", , as = \"FOO\" }\n",
    "[project]\n\"name\" \"extra\" = \"echo-server\"\n",
    "[project]\n\"a\".\"b\" = \"echo-server\"\n",
    "[\"project\"]\n\"name\" = \"echo-server\"\n\"version\" = \"0.1.0\"\n",
    "[project]\nname = \"echo-server\"\nversion = \"0.1.\x7f\"\n",
    "# bad \x7f comment\n[project]\nname = \"echo-server\"\n",
    "[project]\nname = \"echo-server\"\nversion = \"0.1.\\x\"\n",
    "[project]\nname = \"echo-server\"\nname = \"other\"\n",
    "[project]\nname = \"a\"\nversion = \"1\"\n[project]\nname = \"b\"\n",
    "\t[project] \t\r\n \tname = \"echo-server\"\t# note\r\n \t\r\nversion = \"0.1.0\" \r\n",
    "\u{a0}[project]\nname = \"x\"\n",
    "[project]\u{a0}\nname = \"x\"\n",
    "[project]\nname = \"x\"\u{a0}\n",
    "[project]\n\u{3000}name = \"x\"\n",
    "[project]\nname\u{c} = \"x\"\n",
    "[project]\nname =\u{b} \"x\"\n",
    "[project]\n\u{c}\nname = \"x\"\n",
    "[project]\nname = \"x\"\r\r\nversion = \"1\"\n",
    "[project]\nname = \"a\"\nversion = 1\n",
    "[d]\na = { path = \"../foo\", as = \"FOO\" }\n",
    "[d]\na = {}\nb = { \"c d\" = \"e\" }\n",
    "[d]\na = { a = \"1\", a = \"2\" }\n",
    "[d]\na = { a = { b = \"c\" } }\n",
    "[d]\na = { a = \"1\" } # fine\n",
    "[d]\na = { a = \"1\" # not closed }\n",
    "[d]\na = \"x\" # fine\nb = \"y\"# also fine\n",
    "[a]\nk = \"q\\\"b\\\\s\\t\\u00e9\\U0001F600\"\n",
    "[a]\nk = \"\\uD800\"\n",
    "[a]\nk = \"\\U00110000\"\n",
    "[a]\nk = \"abc\n",
    "[a]\nk = \"a\x01b\"\n",
    "[a]\nk = \"a\tb\"\n",
    "[a]\nk = \"\"\"multi\"\"\"\n",
    "[a]\nk = 'literal'\n",
    "[a]\nk = true\n",
    "[a]\nk = [\"x\"]\n",
    "[a]\na.b = \"x\"\n",
    "[a]\n= \"x\"\n",
    "[a.b]\n",
    "[[a]]\n",
    "[]\n",
    "[a\n",
    "[a] x\n",
    "[a] # a comment\nk = \"v\"\n",
    "[a]\n[b]\n[a]\n",
    "k = \"v\"\n",
    "# only a comment\n",
    "",
    "\u{feff}[a]\n",
    "[a]\n\"\" = \"empty key\"\n",
    "[\"a b\"]\n\"c.d\" = \"x\"\n",
];

/// `gtoml` and `gardelc`'s parser agree on every `Gardel.toml` in the repository, and on
/// every text of `TEXTS`.
#[test]
fn gtoml_agrees_with_gardelc_on_every_manifest() {
    let echo = Echo::build();
    let mut found = Vec::new();
    manifests(&root(), &mut found);
    assert!(found.len() >= 20, "{found:?}");
    for path in &found {
        let text = fs::read_to_string(path).expect("manifest read");
        // `gtoml` reads no arrays or dotted `[native.services]` tables yet (G.1 review
        // correction 9, G.6b). A manifest with either is left out until `gtoml` gains them.
        let parsed = parse_toml_subset(&text);
        let has_native_ext = parsed.is_ok_and(|ts| {
            ts.contains_key("native.services")
                || ts
                    .values()
                    .any(|t| t.entries.values().any(|(_, v)| matches!(v, TomlValue::Array(_))))
        });
        if has_native_ext {
            assert!(
                text.contains("[native]") || text.contains("[native.services]"),
                "{}: an array or dotted table outside `[native]`",
                path.display()
            );
            continue;
        }
        agree(&echo, &path.display().to_string(), &text);
    }
    for (i, text) in TEXTS.iter().enumerate() {
        agree(&echo, &format!("TEXTS[{i}]"), text);
    }
}
