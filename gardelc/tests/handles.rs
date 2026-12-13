//! Phase G.6 foreign handles (§11.7, Handles), tested with C shims, so `gcc` alone is needed:
//! one release per handle, at the last drop or at exit, none after exit 70; use after close;
//! the null check; `E0504`, `E0508`, `E0509` and `E0510`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gardelc_handles_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temporary directory");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.path.join(rel);
        fs::create_dir_all(p.parent().expect("a parent")).expect("create parent dirs");
        fs::write(&p, content).expect("write fixture");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn gardelc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gardelc")).current_dir(dir).args(args).output().expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn run(dir: &Path) -> Output {
    let exe = dir.join("build").join(format!("main_bin{}", std::env::consts::EXE_SUFFIX));
    Command::new(&exe).current_dir(dir).output().unwrap_or_else(|e| panic!("run {}: {e}", exe.display()))
}

/// A counter behind a handle. Its release reports on standard error, and `gc_live` counts the
/// counters not yet released.
const SHIM: &str = r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef struct { uint64_t n, id; int closed; } counter;
static uint64_t live = 0;
void *gc_open(uint64_t start) {
    counter *c = malloc(sizeof *c);
    c->n = start; c->id = start; c->closed = 0;
    live++;
    return c;
}
int32_t gc_open_r(uint64_t start, void **out) { *out = gc_open(start); return 0; }
void *gc_open_null(uint64_t start) { (void)start; return NULL; }
int32_t gc_open_r_null(uint64_t start, void **out) { (void)start; *out = NULL; return 0; }
int32_t gc_next(void *p, uint64_t *out) {
    counter *c = p;
    if (c->closed) return 71;
    *out = c->n++;
    return 0;
}
uint64_t gc_peek(void *p) { return ((counter *)p)->n; }
uint64_t gc_live(void) { return live; }
void gc_close(void *p) { ((counter *)p)->closed = 1; }
void gc_release(void *p) {
    counter *c = p;
    fprintf(stderr, "released %llu\n", (unsigned long long)c->id);
    live--;
    free(c);
}
"#;

const HANDLE: &str = "module COUNTER

representation {NONE}
  foreign handle \"gc_release\"

end
";

const CTR: &str = "functions CTR

feature {ANY}

  open(start: U64): IO[COUNTER]
    foreign \"C\" \"gc_open\"
    end

  open_r(start: U64): IO[RESULT[IO_ERROR, COUNTER]]
    foreign \"C\" \"gc_open_r\"
    end

  open_null(start: U64): IO[COUNTER]
    foreign \"C\" \"gc_open_null\"
    end

  open_r_null(start: U64): IO[RESULT[IO_ERROR, COUNTER]]
    foreign \"C\" \"gc_open_r_null\"
    end

  next(c: COUNTER): IO[RESULT[IO_ERROR, U64]]
    foreign \"C\" \"gc_next\"
    end

  peek_small(c: COUNTER): IO[U64]
    foreign \"C\" \"gc_peek\"
    ensure
      small: Result < 15
    end

  live: IO[U64]
    foreign \"C\" \"gc_live\"
    end

  close(c: COUNTER): IO[UNIT]
    foreign \"C\" \"gc_close\"
    end

end
";

/// A project of the counter shim, `COUNTER` and `CTR` in files of their own, and `main`.
fn project(name: &str, main: &str) -> Dir {
    let d = Dir::new(name);
    d.write("Gardel.toml", "[project]\nname = \"h\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/counter.c\"]\n");
    d.write("native/counter.c", SHIM);
    d.write("src/counter.gdl", HANDLE);
    d.write("src/ctr.gdl", CTR);
    d.write("src/main.gdl", main);
    d
}

fn build(d: &Dir) {
    let out = gardelc(&d.path, &["--project", "."]);
    let text = all(&out);
    assert!(out.status.success() && text.contains("0 errors, 0 warnings"), "{text}");
}

const SHOW: &str = "  show(r: RESULT[IO_ERROR, U64]): STRING
    do
      match r
        case Ok(n) then SHOW_TEXT.nat(n)
        case Error(OsError(c)) then if c = 71 then \"closed\" else \"error\" end
        case Error(_) then \"error\"
      end
    end
";

#[test]
fn handles_are_released_once_at_the_last_drop_or_at_exit() {
    let main = format!(
        "program MAIN

feature {{ANY}}

{SHOW}
  -- The counter of 30 is not used after this routine: its last reference goes here.
  scratch(start: U64): IO[RESULT[IO_ERROR, U64]]
    do
      with IO
        c <- CTR.open(start)
        CTR.next(c)
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- CTR.open(10)
        b_res <- CTR.open_r(20)
        x <- CTR.next(a)
        y <- CTR.next(a)
        IO.print_line(show(x).concat(\" \").concat(show(y)))
        CTR.close(a)
        CTR.close(a)
        z <- CTR.next(a)
        IO.print_line(show(z))
        match b_res
          case Ok(b) then
            with IO
              w <- CTR.next(b)
              IO.print_line(show(w))
              scratch(30)
              live <- CTR.live
              IO.print_line(SHOW_TEXT.nat(live))
              IO.exit(0)
            end
          case Error(_) then
            IO.exit(1)
        end
      end
    end

end
"
    );
    let d = project("release", &main);
    build(&d);
    let out = run(&d.path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    let stderr = String::from_utf8_lossy(&out.stderr).replace('\r', "");
    assert_eq!(out.status.code(), Some(0), "{stdout}{stderr}");
    // `close` twice is allowed; a call after it gives status 71. The counter of 30 is released
    // when `scratch` returns, so 2 are alive before the exit, which releases them newest first.
    assert_eq!(stdout, "10 11\nclosed\n20\n2\n");
    assert_eq!(stderr, "released 30\nreleased 20\nreleased 10\n");

    // The trust report gives the handle type and its release symbol.
    let report = all(&gardelc(&d.path, &["--trust-report"]));
    assert!(report.contains("  handle COUNTER  release \"gc_release\"  src/counter.gdl:4\n"), "{report}");
    assert!(report.contains("8 foreign routines (0 pure, 8 effectful), 1 handle type, "), "{report}");

    // The prototypes the build checks the shim against.
    let header = fs::read_to_string(d.path.join("build/gardel_ffi.h")).expect("gardel_ffi.h");
    for proto in ["void gc_release(void*);", "void* gc_open(uint64_t);", "int32_t gc_open_r(uint64_t, void**);", "int32_t gc_next(void*, uint64_t*);"] {
        assert!(header.contains(proto), "{proto} in:\n{header}");
    }
}

#[test]
fn no_handle_is_released_after_a_broken_contract() {
    let d = project(
        "broken",
        "program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- CTR.open(10)
        b <- CTR.open(20)
        n <- CTR.peek_small(b)
        IO.exit(0)
      end
    end

end
",
    );
    build(&d);
    let out = run(&d.path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(70), "{stderr}");
    assert!(stderr.contains("error: foreign contract violated: CTR.peek_small.small"), "{stderr}");
    assert!(!stderr.contains("released"), "a shim's release ran after exit 70:\n{stderr}");
}

#[test]
fn a_null_handle_stops_the_program_with_exit_70() {
    for (routine, call) in [("open_null", "a <- CTR.open_null(1)\n        IO.exit(0)"), ("open_r_null", "a <- CTR.open_r_null(1)\n        IO.exit(0)")] {
        let main = format!(
            "program MAIN

feature {{ANY}}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        {call}
      end
    end

end
"
        );
        let d = project(routine, &main);
        build(&d);
        let out = run(&d.path);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(70), "{routine}: {stderr}");
        assert!(stderr.contains(&format!("error: foreign contract violated: CTR.{routine}.handle")), "{stderr}");
    }
}

/// The diagnostics of `gardelc --no-verify` on a project whose `src/ctr.gdl` and
/// `src/counter.gdl` are given.
fn check(name: &str, handle: &str, ctr: &str) -> String {
    let d = Dir::new(name);
    d.write("Gardel.toml", "[project]\nname = \"h\"\nversion = \"0.1.0\"\n");
    d.write("src/counter.gdl", handle);
    d.write("src/ctr.gdl", ctr);
    all(&gardelc(&d.path, &["--project", ".", "--inspect", "--no-verify"]))
}

#[test]
fn handle_declarations_and_uses_are_checked() {
    // E0509: a pure foreign routine cannot take or give a handle.
    let pure = CTR.replace("  live: IO[U64]", "  peek(c: COUNTER): U64\n    foreign \"C\" \"gc_peek\"\n    end\n\n  live: IO[U64]");
    let text = check("e0509", HANDLE, &pure);
    assert!(text.contains("E0509: foreign_handle_in_pure") && text.contains("CTR.peek"), "{text}");

    // E0510: a handle with a field, with `satisfies`, or not `{NONE}`.
    let field = HANDLE.replace("  foreign handle", "  n: U64\n  foreign handle");
    let text = check("e0510_field", &field, CTR);
    assert!(text.contains("E0510"), "{text}");
    let sat = HANDLE.replace("module COUNTER", "module COUNTER satisfies EQ");
    let text = check("e0510_satisfies", &sat, CTR);
    assert!(text.contains("E0510: foreign_handle_invalid") && text.contains("satisfies no concept"), "{text}");
    let any = HANDLE.replace("{NONE}", "{ANY}");
    let text = check("e0510_any", &any, CTR);
    assert!(text.contains("E0510: foreign_handle_invalid") && text.contains("`{NONE}`"), "{text}");

    // E0508: the release symbol is a C identifier the runtime does not reserve.
    let text = check("e0508", &HANDLE.replace("gc_release", "free"), CTR);
    assert!(text.contains("E0508: foreign_symbol_invalid") && text.contains("release symbol \"free\""), "{text}");

    // E0504: a routine cannot use a release symbol with another signature.
    let text = check("e0504", HANDLE, &CTR.replace("\"gc_close\"", "\"gc_release\""));
    assert!(text.contains("E0504: foreign_symbol_clash") && text.contains("gc_release"), "{text}");

    // A handle has no equality.
    let d = project(
        "compare",
        "program MAIN

feature {ANY}

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        a <- CTR.open(1)
        b <- CTR.open(2)
        IO.exit(if a = b then 1 else 0 end)
      end
    end

end
",
    );
    let text = all(&gardelc(&d.path, &["--project", ".", "--inspect", "--no-verify"]));
    assert!(text.contains("[ERROR]"), "two handles were compared:\n{text}");
}
