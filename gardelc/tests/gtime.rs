//! `gtime` (Task H.11): dates, instants and RFC 3339. The package verifies, every case of
//! `gtime/tests/cases.txt` holds in C, run by `gardelc test`, and a client proves the round
//! trips and the order of days through the contracts alone, while false claims about them are
//! refused.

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
/// accepts every case: the leap year rules at each century, the ends of the range, RFC 3339
/// and HTTP dates against Python's `datetime`, and the texts `parse` refuses.
#[test]
fn gtime_verifies_and_holds_every_case() {
    let cache = std::env::temp_dir().join(format!("gardelc_gtime_{}_cache", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .args(["test"])
        .arg(root().join("gtime"))
        .output()
        .expect("gardelc runs");
    assert!(out.status.success(), "{}", all(&out));
    assert!(all(&out).contains("[test] GTIME_TEST ... ok"), "{}", all(&out));
    drop(fs::remove_dir_all(&cache));
}

/// A project of its own that depends on `packages`, with `source` as its one file `file`,
/// checked under `--strict`: its directory, which the caller removes, and the compiler's output.
fn project(name: &str, packages: &[&str], file: &str, source: &str) -> (PathBuf, Output) {
    let dir = std::env::temp_dir().join(format!("gardelc_gtime_{}_{name}", std::process::id()));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("src")).expect("temporary directory");
    let mut manifest =
        format!("[project]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\n", name.replace('_', "-"));
    for p in packages {
        let path = root().join(p).canonicalize().expect("the package exists");
        let path = path.to_string_lossy().replace('\\', "/").replace("//?/", "");
        manifest.push_str(&format!("{p} = {{ path = \"{path}\" }}\n"));
    }
    fs::write(dir.join("Gardel.toml"), manifest).expect("manifest");
    fs::write(dir.join("src").join(file), source).expect("source file");
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir)
        .env("GARDEL_CACHE_DIR", dir.join("cache"))
        .args(["--project", ".", "--strict"])
        .output()
        .expect("gardelc runs");
    (dir, out)
}

/// A client of `gtime` alone, checked and removed.
fn check(name: &str, source: &str) -> Output {
    let (dir, out) = project(name, &["gtime"], "client.gdl", source);
    drop(fs::remove_dir_all(&dir));
    out
}

/// The round trips and the order of days, each used by a client.
const CLIENT: &str = r#"functions CLIENT

feature {ANY}

  -- A day is the day of its number.
  same_day(d: DATE): DATE
    do
      DATE.from_days(d.to_days)
    ensure
      same: Result = d
    end

  -- The number of a day is the number it was made from.
  same_number(n: I64): I64
    require
      in_range: n >= CALENDAR.first_day and n <= CALENDAR.last_day
    do
      DATE.from_days(n).to_days
    ensure
      same: Result = n
    end

  -- An earlier day has a smaller number.
  fewer(a: DATE, b: DATE): BOOL
    require
      earlier: a.before(b)
    do
      check
        order: DATE.increasing(a, b)
      end
      a.to_days < b.to_days
    ensure
      holds: Result
    end

  -- A day and time is the day and time of its instant.
  same_clock(x: DATE_TIME): DATE_TIME
    do
      DATE_TIME.of(x.instant)
    ensure
      same: Result = x
    end

  -- What `format` writes, `parse` reads back.
  again(t: INSTANT): RESULT[TIME_ERROR, INSTANT]
    do
      RFC3339.parse(RFC3339.format(t))
    ensure
      back: Result = Ok(t)
    end

  -- The leap year rules, as a client sees them.
  leap_days: BOOL
    do
      TIME.date(2024, 2, 29).is_some and TIME.date(2023, 2, 29).is_none and TIME.date(2000, 2, 29).is_some
        and TIME.date(1900, 2, 29).is_none
    ensure
      holds: Result
    end

  -- A fixed instant needs no check.
  fixed: STRING
    do
      RFC3339.format(INSTANT.from_millis(784111777000))
    end

  -- A clock's reading, as text, when it falls in years 1 to 9999.
  stamp(ms: I64): STRING
    do
      match TIME.instant(ms)
        case Some(t) then RFC3339.format(t)
        case None then ""
      end
    end

end
"#;

/// Claiming the day after a day is the same day.
const NEXT_DAY: &str = r#"functions CLIENT

feature {ANY}

  next(d: DATE): DATE
    require
      not_last: d.to_days < CALENDAR.last_day
    do
      DATE.from_days(d.to_days + 1)
    ensure
      same: Result = d
    end

end
"#;

/// Claiming a later day has a smaller number.
const REVERSED: &str = r#"functions CLIENT

feature {ANY}

  fewer(a: DATE, b: DATE): BOOL
    require
      earlier: a.before(b)
    do
      check
        order: DATE.increasing(a, b)
      end
      b.to_days < a.to_days
    ensure
      holds: Result
    end

end
"#;

/// Claiming every text reads back as the epoch.
const EPOCH: &str = r#"functions CLIENT

feature {ANY}

  again(t: INSTANT): RESULT[TIME_ERROR, INSTANT]
    do
      RFC3339.parse(RFC3339.format(t))
    ensure
      back: Result = Ok(INSTANT.epoch)
    end

end
"#;

#[test]
fn a_client_proves_the_round_trips_and_the_order() {
    let out = check("round_trips", CLIENT);
    assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
}

#[test]
fn false_claims_about_days_and_texts_are_refused() {
    for (name, source, clause) in [
        ("next_day", NEXT_DAY, "condition `same` failed"),
        ("reversed", REVERSED, "condition `holds` failed"),
        ("epoch", EPOCH, "condition `back` failed"),
    ] {
        let out = check(name, source);
        assert!(!out.status.success(), "{name}: {}", all(&out));
        assert!(all(&out).contains(clause), "{name}: {}", all(&out));
    }
}

/// A server's answer with the time read from a clock, and with a date that would break the
/// head, which `ghttp` leaves out.
const DATED: &str = r#"program DATED

feature {ANY}

  show(wire: BYTES): STRING
    do
      match STRING.from_utf8(wire)
        case Ok(s) then s
        case Error(_) then "not text"
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      let t = INSTANT.from_millis(784111777000)
      let dated = HTTP_SERIALIZER.serialize_dated(HTTP_RESPONSE.ok_text("hi"), False, False, HTTP_DATE.format(t))
      let broken = HTTP_SERIALIZER.serialize_dated(HTTP_RESPONSE.ok_text("hi"), False, False, "x\r\nSet-Cookie: a=b")
      with IO
        IO.print_line(show(dated))
        IO.print_line("--")
        IO.print_line(show(broken))
        IO.exit(0)
      end
    end

end
"#;

#[test]
fn ghttp_sends_the_date_it_is_given() {
    let (dir, out) = project("dated", &["gtime", "ghttp"], "dated.gdl", DATED);
    assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
    let bin = dir.join("build").join(format!("dated_bin{}", std::env::consts::EXE_SUFFIX));
    let run = Command::new(&bin).output().expect("the program runs");
    drop(fs::remove_dir_all(&dir));
    // Each CR is dropped: the program's own and, on Windows, the one standard output adds.
    let text = String::from_utf8_lossy(&run.stdout).replace('\r', "");
    let (dated, broken) = text.split_once("--\n").expect("two answers");
    assert!(dated.starts_with("HTTP/1.1 200\nDate: Sun, 06 Nov 1994 08:49:37 GMT\n"), "{text}");
    assert!(dated.ends_with("\n\nhi\n"), "{text}");
    assert!(
        broken.starts_with("HTTP/1.1 200\n") && !broken.contains("Date") && !broken.contains("Set-Cookie"),
        "{text}"
    );
}
