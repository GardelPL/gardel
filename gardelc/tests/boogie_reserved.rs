//! Names that Boogie reserves and Gardel does not (`old`, `var`, `type`, `function`, `int`):
//! a parameter, a `let`, a `match` binder, a lambda parameter and a quantified variable may be
//! called so. Each was a parse error in the emitted Boogie, and the module was `E0199`. So was
//! `fuel`, the name of the first parameter of every function `gardelc` emits.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = "program KW

feature {ANY}

  pick(old: OPTION[NAT], type: NAT): NAT
    require
      small: type < 100
    do
      let var = type + 1
      match old
        case Some(old) then if old < 100 then old + var else var end
        case None then var
      end
    ensure
      bounded: Result <= 200
      none: old.is_none implies Result = type + 1
CLAIM    end

  twice(function: (x: NAT) -> NAT, n: NAT): NAT
    require
      small: n < 10
    do
      function(n)
    end

  size(xs: LIST[NAT]): NAT
    do
      xs.length
    ensure
      all: forall int: NAT. int < Result implies int < xs.length
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        IO.print_line(NUMBER_TEXT.nat_to_text(pick(Some(5), 7)))
        IO.print_line(NUMBER_TEXT.nat_to_text(pick(None, 7)))
        IO.print_line(NUMBER_TEXT.nat_to_text(twice(fn(old: NAT): NAT do if old < 100 then old + 1 else old end end, 3)))
        IO.exit(0)
      end
    end

end
";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn run(name: &str, claim: &str) -> (Dir, Output) {
    run_files(name, &[("kw.gdl", &PROGRAM.replace("CLAIM", claim))])
}

fn run_files(name: &str, files: &[(&str, &str)]) -> (Dir, Output) {
    let dir = Dir(std::env::temp_dir().join(format!("gardelc_reserved_{}_{name}", std::process::id())));
    drop(fs::remove_dir_all(&dir.0));
    fs::create_dir_all(&dir.0).expect("temporary directory");
    for (file, source) in files {
        fs::write(dir.0.join(file), source).expect("source");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir.0)
        .env("GARDEL_CACHE_DIR", dir.0.join("cache"))
        .args(files.iter().map(|(file, _)| *file))
        .args(["--strict", "--run"])
        .output()
        .expect("gardelc runs");
    (dir, out)
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn names_boogie_reserves_verify_and_run() {
    let (_dir, out) = run("ok", "");
    let text = all(&out);
    assert!(out.status.success() && text.contains("0 errors, 0 warnings"), "{text}");
    let printed: Vec<&str> = text.lines().filter(|l| l.trim().parse::<u64>().is_ok()).map(str::trim).collect();
    assert_eq!(printed, ["13", "8", "4"], "{text}");
}

const TANK: &str = "module TANK

representation {NONE}
  fuel: NAT

create {ANY}

  make(fuel: NAT): TANK
    do
      { fuel = fuel }
    ensure
      holds: Result.level = fuel
    end

feature {ANY}

  level: NAT
    do
      Current.fuel
    end

  burn(fuel: NAT, acc: NAT): NAT
    require
      small: fuel + acc <= 1000
    variant
      fuel
    do
      if fuel = 0 then acc else Current.burn(fuel - 1, acc + 1) end
    ensure
      all: Result = fuel + acc
CLAIM    end

end
";

const FUEL: &str = "program FUEL

feature {ANY}

  size(xs: LIST[NAT]): NAT
    do
      let fuel = xs.length
      fuel
    ensure
      all: forall fuel: NAT. fuel < Result implies fuel < xs.length
    end

  twice(f: (x: NAT) -> NAT, n: NAT): NAT
    do
      f(f(n))
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      with IO
        IO.print_line(NUMBER_TEXT.nat_to_text(TANK.make(5).burn(3, 4)))
        IO.print_line(NUMBER_TEXT.nat_to_text(TANK.make(5).level))
        IO.print_line(NUMBER_TEXT.nat_to_text(size(LIST.empty.prepend(2).prepend(1))))
        IO.print_line(NUMBER_TEXT.nat_to_text(twice(fn(fuel: NAT): NAT do if fuel < 100 then fuel + 1 else fuel end end, 8)))
        IO.exit(0)
      end
    end

end
";

/// `fuel` as a parameter, a field, a `let`, a lambda parameter and a quantified variable.
#[test]
fn a_name_may_be_fuel() {
    let (_dir, out) = run_files("fuel", &[("tank.gdl", &TANK.replace("CLAIM", "")), ("fuel.gdl", FUEL)]);
    let text = all(&out);
    assert!(out.status.success() && text.contains("0 errors, 0 warnings"), "{text}");
    let printed: Vec<&str> = text.lines().filter(|l| l.trim().parse::<u64>().is_ok()).map(str::trim).collect();
    assert_eq!(printed, ["7", "5", "2", "10"], "{text}");

    let (_dir, out) = run_files("fuel_lie", &[("tank.gdl", &TANK.replace("CLAIM", "      claim: Result = fuel\n")), ("fuel.gdl", FUEL)]);
    assert!(!out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("condition `claim` failed"), "{}", all(&out));
}

/// The renamed parameters still mean what they meant: a false claim about them is refused.
#[test]
fn a_claim_about_a_renamed_name_is_refused() {
    let (_dir, out) = run("lie", "      claim: old.is_none implies Result = type\n");
    assert!(!out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("condition `claim` failed"), "{}", all(&out));
}
