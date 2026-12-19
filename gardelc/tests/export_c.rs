//! Export to C (Task G.9, `plan/ffi/export.md`): `export "C" "<symbol>"` on a routine of a
//! `functions` module makes it a C entry point of a library. The checks: where a mark may
//! stand, the types that cross, symbols, and `require` clauses that compile to a check at
//! entry or are `trusted`. Then the build: a package with exports becomes a shared and a
//! static library with a header, and `examples/json_check` is called from C (through both,
//! from 8 threads) and from Python (`ctypes`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("gardelc_export_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).expect("temporary directory");
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// `src` as `file`, checked with no proof.
fn check(dir: &Dir, file: &str, src: &str) -> Output {
    let path = dir.0.join(file);
    fs::write(&path, src).expect("the source");
    Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir.0)
        .args([path.to_str().expect("a UTF-8 path"), "--inspect", "--no-verify"])
        .output()
        .expect("gardelc runs")
}

/// A `functions` module named `M` with `routines`, each indented as in a file.
fn functions(routines: &str) -> String {
    format!("functions M\n\nfeature {{ANY}}\n\n{routines}\nend\n")
}

const GOOD: &str = r#"  capped(a: NAT, cap: NAT): NAT
    export "C" "m_capped"
    require
      small: a <= cap
      trusted roomy: a + 1 > 0
    do
      a
    end

  echo(s: STRING, b: BYTES, c: CHAR, f: F64, t: BOOL, i: I64, u: U64): STRING
    export "C" "m_echo"
    do
      s
    end

  raw(b: BYTES): BYTES
    export "C" "m_raw"
    do
      b
    end
"#;

#[test]
fn an_export_with_crossing_types_and_checkable_requires_is_accepted() {
    let dir = Dir::new("good");
    let out = check(&dir, "m.gdl", &functions(GOOD));
    assert!(out.status.success(), "{}", all(&out));
    // The formatter puts the mark where it puts `foreign`, and keeps it.
    let path = dir.0.join("m.gdl");
    let fmt = Command::new(env!("CARGO_BIN_EXE_gardelc")).args(["fmt", "--check", path.to_str().expect("a path")]).output().expect("fmt runs");
    assert!(fmt.status.success(), "{}", all(&fmt));
}

/// Each mistake, alone, gives its code at the line of the mark or of what is wrong.
#[test]
fn each_misuse_of_an_export_is_refused_where_it_is() {
    let routine = |name: &str, sig: &str, sym: &str, extra: &str| {
        format!("  {name}{sig}\n    export \"C\" \"{sym}\"\n{extra}    do\n      0\n    end\n")
    };
    let cases: Vec<(&str, String, &str, usize)> = vec![
        (
            "a require that does not compile",
            functions(&routine("f", "(a: NAT, cap: NAT): NAT", "m_f", "    require\n      sum: a + 1 <= cap\n")),
            "E0511: export_require_unchecked",
            8,
        ),
        ("a parameter that does not cross", functions(&routine("f", "(xs: LIST[NAT]): NAT", "m_f", "")), "E0501: foreign_type_not_crossable", 5),
        ("a result that does not cross", functions("  f(a: NAT): OPTION[NAT]\n    export \"C\" \"m_f\"\n    do\n      Some(a)\n    end\n"), "E0501: foreign_type_not_crossable", 5),
        (
            "one symbol twice",
            functions(&format!("{}\n{}", routine("f", ": NAT", "m_f", ""), routine("g", ": NAT", "m_f", ""))),
            "E0504: foreign_symbol_clash",
            12,
        ),
        ("a reserved symbol", functions(&routine("f", ": NAT", "gardel_f", "")), "E0508: foreign_symbol_invalid", 6),
        ("a symbol that is not a C identifier", functions(&routine("f", ": NAT", "m-f", "")), "E0508: foreign_symbol_invalid", 6),
        ("an ABI that is not C", functions("  f: NAT\n    export \"Rust\" \"m_f\"\n    do\n      0\n    end\n"), "E0508: foreign_symbol_invalid", 6),
        ("type parameters", functions("  f[A](x: A): NAT\n    export \"C\" \"m_f\"\n    do\n      0\n    end\n"), "E0503: foreign_misplaced", 6),
        (
            "a module that is not `functions`",
            "program P\n\nfeature {ANY}\n\n  f: NAT\n    export \"C\" \"p_f\"\n    do\n      0\n    end\n\n  main(args: SEQ[STRING]): IO[EXIT_CODE]\n    do\n      IO.exit(0)\n    end\n\nend\n".to_string(),
            "E0503: foreign_misplaced",
            6,
        ),
        (
            "a foreign routine",
            functions("  f(b: BYTES): NAT\n    export \"C\" \"m_f\"\n    foreign \"C\" \"m_f_shim\"\n    end\n"),
            "E0503: foreign_misplaced",
            6,
        ),
        (
            "a trusted require on a routine not exported",
            functions("  f(a: NAT): NAT\n    require\n      trusted pos: a + 1 > 0\n    do\n      a\n    end\n"),
            "E0506: trusted_outside_foreign",
            7,
        ),
    ];
    for (i, (what, src, code, line)) in cases.into_iter().enumerate() {
        let dir = Dir::new(&format!("bad{i}"));
        let out = check(&dir, "m.gdl", &src);
        let text = all(&out);
        assert!(!out.status.success(), "{what}: accepted\n{src}\n{text}");
        // The path is as given, absolute; the file and line end it.
        let at = format!("m.gdl:{line}:");
        let found = text.lines().any(|l| l.contains(code) && l.contains(&at));
        assert!(found, "{what}: no `{code}` at `{at}`\n{src}\n{text}");
    }
}

/// A package whose routines verify, with checked and `trusted` `require` clauses.
const LIBRARY: &str = r#"functions TINY

feature {ANY}

  capped(a: NAT, b: NAT, cap: NAT): NAT
    export "C" "tiny_capped"
    require
      small: a <= cap
      trusted sane: a + b >= a
    do
      if b > cap - a then cap else a + b end
    ensure
      bounded: Result <= cap
    end

  twice(s: STRING): STRING
    export "C" "tiny_twice"
    require
      short: s.byte_length <= 1000000
    do
      s.concat(s)
    end

  tail(b: BYTES, n: NAT): BYTES
    export "C" "tiny_tail"
    require
      fits: n <= b.length
    do
      b.slice(n, b.length)
    end

  pick(flag: BOOL, c: CHAR): CHAR
    export "C" "tiny_pick"
    do
      if flag then c else 'x' end
    end

end
"#;

/// A C caller of the static library: each status, the clause that broke, the copies.
const CALLER: &str = r#"#include <stdio.h>
#include <string.h>
#include "tiny_m.h"
static int fails = 0;
#define CHECK(c) do { if (!(c)) { printf("FAIL line %d: %s\n", __LINE__, #c); fails++; } } while (0)
int main(void) {
    uint64_t v = 99;
    CHECK(strcmp(tiny_m_failure(), "") == 0);
    CHECK(tiny_capped(3, 4, 10, &v) == 0 && v == 7);
    CHECK(tiny_capped(3, 40, 10, &v) == 0 && v == 10);
    v = 99;
    CHECK(tiny_capped(11, 4, 10, &v) == 1 && v == 99);
    CHECK(strcmp(tiny_m_failure(), "TINY.capped.small") == 0);
    CHECK(tiny_capped(1, 1, 1, NULL) == 2);
    tiny_m_bytes o;
    char s[] = "h\xc3\xa9";
    CHECK(tiny_twice((const uint8_t *)s, 3, &o) == 0 && o.len == 6);
    s[0] = 'X';
    CHECK(memcmp(o.data, "h\xc3\xa9h\xc3\xa9", 6) == 0);
    tiny_m_free(o.data);
    CHECK(tiny_twice((const uint8_t *)"\xc3", 1, &o) == 2);
    CHECK(tiny_twice((const uint8_t *)"\xc0\x80", 2, &o) == 2);
    CHECK(tiny_twice((const uint8_t *)"\xed\xa0\x80", 3, &o) == 2);
    CHECK(tiny_twice((const uint8_t *)"\xf4\x90\x80\x80", 4, &o) == 2);
    CHECK(tiny_twice(NULL, 0, &o) == 0 && o.len == 0);
    tiny_m_free(o.data);
    CHECK(tiny_twice(NULL, 1, &o) == 2);
    const uint8_t b[] = {1, 2, 3, 4, 5};
    CHECK(tiny_tail(b, 5, 2, &o) == 0 && o.len == 3 && o.data[0] == 3 && o.data[2] == 5);
    tiny_m_free(o.data);
    CHECK(tiny_tail(b, 5, 6, &o) == 1 && strcmp(tiny_m_failure(), "TINY.tail.fits") == 0);
    uint32_t c = 0;
    CHECK(tiny_pick(1, 0x1F600, &c) == 0 && c == 0x1F600);
    CHECK(tiny_pick(0, 0x1F600, &c) == 0 && c == 'x');
    CHECK(tiny_pick(2, 'a', &c) == 2);
    CHECK(tiny_pick(1, 0xD800, &c) == 2);
    CHECK(tiny_pick(1, 0x110000, &c) == 2);
    printf(fails ? "FAILED %d\n" : "ok\n", fails);
    return fails != 0;
}
"#;

/// A root with exports and no program is built as a shared and a static library with a
/// header; the trust report lists the exports and the `trusted` clause.
#[test]
fn a_package_with_exports_is_built_as_c_libraries() {
    let dir = Dir::new("library");
    fs::create_dir_all(dir.0.join("src")).expect("src");
    fs::write(dir.0.join("Gardel.toml"), "[project]\nname = \"tiny-m\"\nversion = \"0.1.0\"\n").expect("manifest");
    fs::write(dir.0.join("src/tiny.gdl"), LIBRARY).expect("source");
    let gardelc = env!("CARGO_BIN_EXE_gardelc");
    let out = Command::new(gardelc).current_dir(&dir.0).args(["--project", "."]).output().expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    let shared = if cfg!(windows) { "build/tiny_m.dll" } else { "build/libtiny_m.so" };
    for f in [shared, "build/libtiny_m.a", "build/tiny_m.h"] {
        assert!(dir.0.join(f).is_file(), "{f} is missing:\n{}", all(&out));
    }
    let header = fs::read_to_string(dir.0.join("build/tiny_m.h")).expect("header");
    for proto in [
        "int32_t tiny_capped(uint64_t a, uint64_t b, uint64_t cap, uint64_t *out);",
        "int32_t tiny_twice(const uint8_t *s, size_t s_len, tiny_m_bytes *out);",
        "int32_t tiny_tail(const uint8_t *b, size_t b_len, uint64_t n, tiny_m_bytes *out);",
        "int32_t tiny_pick(uint8_t flag, uint32_t c, uint32_t *out);",
        "require trusted sane: ((a + b) >= a)",
    ] {
        assert!(header.contains(proto), "{proto} is not in the header:\n{header}");
    }

    // A second build has nothing to do.
    let again = Command::new(gardelc).current_dir(&dir.0).args(["--project", "."]).output().expect("gardelc runs");
    assert!(all(&again).contains("C libraries up to date"), "{}", all(&again));

    fs::write(dir.0.join("caller.c"), CALLER).expect("caller");
    let exe = dir.0.join(format!("caller{}", std::env::consts::EXE_SUFFIX));
    let cc = Command::new("gcc")
        .current_dir(&dir.0)
        .args(["-O2", "-Ibuild", "caller.c", "build/libtiny_m.a", "-o"])
        .arg(&exe)
        .output()
        .expect("gcc runs");
    assert!(cc.status.success(), "{}", all(&cc));
    let run = Command::new(&exe).output().expect("the caller runs");
    assert!(run.status.success() && all(&run).contains("ok"), "{}", all(&run));

    let trust = Command::new(gardelc).args(["--trust-report"]).arg(&dir.0).output().expect("trust report");
    let text = all(&trust);
    assert!(text.contains("export TINY.capped(a: NAT, b: NAT, cap: NAT): NAT  \"tiny_capped\"  src/tiny.gdl:6"), "{text}");
    assert!(text.contains("trusted require sane: ((a + b) >= a)"), "{text}");
    assert!(text.contains("4 exports to C"), "{text}");
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The first of `python3` and `python` that runs `--version`. On Windows `python3` may be the
/// Store's alias, which does not.
fn python() -> String {
    for name in ["python3", "python"] {
        let ok = Command::new(name)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            return name.to_string();
        }
    }
    panic!("this test needs Python: neither `python3 --version` nor `python --version` runs");
}

/// `examples/json_check` (X10): it verifies under `--strict` and is built as both libraries.
/// Its C caller checks each status and calls from 8 threads at once, through the shared
/// library and then the static one; its Python caller loads the shared library through
/// `ctypes`; and the C caller writes a document canonically.
#[test]
fn json_check_is_called_from_c_and_python() {
    let dir = Dir::new("json_check");
    let example = root().join("examples/json_check");
    let gardelc = env!("CARGO_BIN_EXE_gardelc");
    let build = Command::new(gardelc)
        .current_dir(&dir.0)
        .args(["--project", &example.to_string_lossy(), "--strict"])
        .output()
        .expect("gardelc runs");
    assert!(build.status.success() && all(&build).contains("0 errors, 0 warnings"), "{}", all(&build));
    let b = dir.0.join("build");
    let shared = b.join(if cfg!(windows) { "json_check.dll" } else { "libjson_check.so" });
    assert!(shared.is_file() && b.join("libjson_check.a").is_file(), "{}", all(&build));

    let exe = std::env::consts::EXE_SUFFIX;
    let caller = |name: &str, lib: &[String]| -> PathBuf {
        let out_path = b.join(format!("{name}{exe}"));
        let cc = Command::new("gcc")
            .args(["-O2", "-Wall", "-Werror", "-I"])
            .arg(&b)
            .arg(example.join("caller.c"))
            .args(lib)
            .arg("-o")
            .arg(&out_path)
            .args(if cfg!(windows) { &[][..] } else { &["-lpthread"][..] })
            .output()
            .expect("gcc runs");
        assert!(cc.status.success(), "{}", all(&cc));
        out_path
    };
    let run = |exe: &Path, args: &[&str], input: &[u8]| -> Output {
        use std::io::Write as _;
        let mut child = Command::new(exe)
            .args(args)
            .env("LD_LIBRARY_PATH", &b)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("the caller runs");
        child.stdin.take().expect("stdin").write_all(input).expect("input");
        child.wait_with_output().expect("the caller ends")
    };

    let shared_lib: Vec<String> = if cfg!(windows) {
        vec![shared.to_string_lossy().into_owned()]
    } else {
        vec![format!("-L{}", b.display()), "-ljson_check".to_string()]
    };
    let dynamic = caller("caller_shared", &shared_lib);
    let out = run(&dynamic, &["--self-test"], b"");
    assert!(out.status.success() && all(&out).contains("ok"), "{}", all(&out));
    let out = run(&dynamic, &[], b"{\"x\": [1, 2], \"a\": \"b\"}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).replace('\r', ""), "{\"a\":\"b\",\"x\":[1,2]}\n", "{}", all(&out));
    let out = run(&dynamic, &[], b"{\"x\": ");
    assert_eq!(out.status.code(), Some(1), "{}", all(&out));

    let fixed = caller("caller_static", &[b.join("libjson_check.a").to_string_lossy().into_owned()]);
    let out = run(&fixed, &["--self-test"], b"");
    assert!(out.status.success() && all(&out).contains("ok"), "{}", all(&out));

    let py = Command::new(python()).arg(example.join("caller.py")).arg(&shared).output().expect("python runs");
    assert!(py.status.success() && all(&py).contains("ok"), "{}", all(&py));
}
