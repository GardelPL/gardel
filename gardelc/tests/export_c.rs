//! Export to C (Task G.9, `plan/ffi/export.md`): `export "C" "<symbol>"` on a routine of a
//! `functions` module makes it a C entry point of a library. The checks: where a mark may
//! stand, the types that cross, symbols, and `require` clauses that compile to a check at
//! entry or are `trusted`.

use std::fs;
use std::path::PathBuf;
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
