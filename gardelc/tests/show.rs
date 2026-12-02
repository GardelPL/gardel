//! `SHOW` (Task H.6b): a client proves the text of a number, a truth value, a character, a
//! string, an option, a list, a derived enumeration's and one written by hand, through the
//! contracts alone; a false claim about a shown value is refused; the texts are printed by C;
//! and a type with no instance is refused.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// The suffix gardelc gives an executable: `.exe` on Windows, none elsewhere.
const EXE: &str = std::env::consts::EXE_SUFFIX;

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(name: &str, sources: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("gardelc_show_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(dir.join("src")).expect("temporary directory");
        let package = name.replace('_', "-");
        let manifest = format!("[project]\nname = \"{package}\"\nversion = \"0.1.0\"\n");
        fs::write(dir.join("Gardel.toml"), manifest).expect("manifest");
        for (file, text) in sources {
            fs::write(dir.join("src").join(file), text).expect("source file");
        }
        Self { dir }
    }

    fn check(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_gardelc"))
            .current_dir(&self.dir)
            .env("GARDEL_CACHE_DIR", self.dir.join("cache"))
            .args(["--project", ".", "--strict"])
            .output()
            .expect("gardelc runs")
    }

    /// What the built program prints.
    fn run(&self) -> String {
        let out = Command::new(self.dir.join("build").join(format!("main_bin{EXE}"))).output().expect("the program runs");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("UTF-8 output").replace("\r\n", "\n")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn assert_ok(out: &Output) {
    assert!(out.status.success(), "{}", all(out));
    assert!(all(out).contains("0 errors, 0 warnings"), "{}", all(out));
}

/// An enumeration whose `show` the compiler writes.
const LEVEL: &str = "module LEVEL satisfies SHOW

representation {ANY}
  | Low
  | High

end
";

/// A generic that knows only that its parameter has a text.
const TWICE: &str = "module TWICE[T: SHOW]

create {ANY}

  twice(x: T): STRING
    require
      fits: x.show.byte_length <= 9223372036854775807
    do
      x.show.concat(x.show)
    ensure
      len: Result.byte_length = 2 * x.show.byte_length
      chars: Result.chars = x.show.chars.append(x.show.chars)
    end

end
";

/// A record whose `show` is written by hand.
const POINT: &str = "module POINT satisfies SHOW

representation {ANY}
  x: NAT
  y: NAT

create {ANY}

  at(x: NAT, y: NAT): POINT
    do
      { x = x, y = y }
    ensure
      x: Result.x = x
      y: Result.y = y
    end

feature {ANY}

  show: STRING
    do
      STRING_BUILDER.empty.add_nat(Current.x).add_char('/').add_nat(Current.y).to_string
    ensure
      text: Result.chars = NUMBER_TEXT.nat_to_text(Current.x).chars.append(LIST.singleton('/')).append(NUMBER_TEXT.nat_to_text(Current.y).chars)
      short: Result.byte_length <= 44
    end

end
";

/// One routine per claim, each proven through the contracts of `SHOW`'s instances.
fn client(claims: &[(&str, &str, &str, &str)]) -> String {
    let mut out = String::from(
        "module CLIENT

create {ANY}

  pair: LIST[NAT]
    do
      LIST.empty.prepend(2).prepend(1)
    ensure
      def: Result = LIST.empty.prepend(2).prepend(1)
    end
",
    );
    for (name, params, body, claim) in claims {
        let (params, require) = match *params {
            "" => (String::new(), String::new()),
            p => {
                let (decl, premise) = p.split_once(" | ").expect("parameters | premise");
                (format!("({decl})"), format!("    require\n      premise: {premise}\n"))
            }
        };
        out.push_str(&format!(
            "\n  {name}{params}: STRING\n{require}    do\n      {body}\n    ensure\n      claim: {claim}\n    end\n"
        ));
    }
    out.push_str("\nend\n");
    out
}

#[test]
fn a_client_proves_what_show_writes() {
    let facts = client(&[
        ("number", "", "42.show", "Result.chars = \"42\".chars"),
        ("negative", "i: I64 | i = 0 - 5", "i.show", "Result.chars = \"-5\".chars"),
        ("truth", "", "False.show", "Result.chars = \"False\".chars"),
        ("letter", "", "'a'.show", "Result.chars = \"'a'\".chars"),
        ("quote", "", "\"a\\\"b\".show", "Result.chars = \"\\\"a\\\\\\\"b\\\"\".chars"),
        ("some_pair", "", "Some(CLIENT.pair).show", "Result.chars = \"Some([1, 2])\".chars"),
        ("nothing", "o: OPTION[STRING] | o.is_none", "o.show", "Result.chars = \"None\".chars"),
        ("level", "", "High.show", "Result.chars = \"High\".chars"),
        ("levels", "", "LIST.empty.prepend(High).prepend(Low).show", "Result.chars = \"[Low, High]\".chars"),
        ("doubled", "", "TWICE.twice(7)", "Result.chars = \"77\".chars"),
        (
            "point",
            "p: POINT | p.x = p.x",
            "Some(p).show",
            "Result.chars = SHOW_OPTION.opening.append(p.show.chars).append(LIST.singleton(')'))",
        ),
    ]);
    let p = Project::new("facts", &[("level.gdl", LEVEL), ("twice.gdl", TWICE), ("point.gdl", POINT), ("client.gdl", &facts)]);
    assert_ok(&p.check());
}

#[test]
fn a_false_claim_about_a_shown_value_is_refused() {
    let lies = [
        ("number", "", "42.show", "Result.chars = \"43\".chars"),
        ("negative", "i: I64 | i = 0 - 5", "i.show", "Result.chars = \"5\".chars"),
        ("truth", "", "True.show", "Result.byte_length = 5"),
        ("letter", "", "'a'.show", "Result.chars = \"a\".chars"),
        ("quote", "", "\"ab\".show", "Result.chars = \"ab\".chars"),
        ("some_pair", "", "Some(CLIENT.pair).show", "Result.chars = \"Some([1,2])\".chars"),
        ("level", "", "High.show", "Result.chars = \"Low\".chars"),
        ("doubled", "", "TWICE.twice(7)", "Result.chars = \"7\".chars"),
    ];
    let p = Project::new("lies", &[("level.gdl", LEVEL), ("twice.gdl", TWICE), ("client.gdl", &client(&lies))]);
    let out = p.check();
    let text = all(&out);
    assert!(!out.status.success(), "{text}");
    for (name, ..) in lies {
        assert!(text.contains(&format!("`claim` failed in `{name}`")), "`{name}` must be refused:\n{text}");
    }
    // A lie refused only by a timeout proves nothing.
    assert!(!text.contains("Timeout") && !text.contains("gave up"), "{text}");
    // Through a bound, a text is only some `STRING`.
    let empty = "module EMPTY[T: SHOW]

create {ANY}

  shown(x: T): STRING
    do
      x.show
    ensure
      claim: Result.byte_length > 0
    end

end
";
    assert!(all(&Project::new("bound", &[("empty.gdl", empty)]).check()).contains("`claim` failed in `shown`"));
}

#[test]
fn show_runs_in_c() {
    let p = Project::new(
        "runtime",
        &[("level.gdl", LEVEL), ("twice.gdl", TWICE), ("point.gdl", POINT), ("main.gdl", include_str!("show_program.gdl"))],
    );
    assert_ok(&p.check());
    assert_eq!(
        p.run(),
        "Some([1, 2]) 18446744073709551615 False \"tab\\there \\\"q\\\" back\\\\slash\\n\" High LowLow [Some([1, 2]), Some([]), None] ['é', '\\'', '\\t', '\\u{1}', '\\u{7F}'] [Low, High] Some(3/4)\n-9223372036854775808\n0\n"
    );
}

#[test]
fn a_type_with_no_instance_is_refused() {
    let plain = "module PLAIN

representation {ANY}
  n: NAT

end
";
    let user = "module USER

create {ANY}

  shown(xs: LIST[PLAIN]): STRING
    do
      xs.show
    end

end
";
    let out = Project::new("no_instance", &[("plain.gdl", plain), ("user.gdl", user)]).check();
    assert!(!out.status.success() && all(&out).contains("E0317: unsatisfied_bound"), "{}", all(&out));
    let record = "module RECORD satisfies SHOW

representation {ANY}
  n: NAT

end
";
    let out = Project::new("not_derived", &[("record.gdl", record)]).check();
    assert!(!out.status.success() && all(&out).contains("E0323: underivable_instance"), "{}", all(&out));
    // A shown value is a `STRING` to the name checker, which then knows what it has.
    let typo = "module TYPO

create {ANY}

  size(n: NAT): NAT
    do
      n.show.nope
    end

end
";
    let out = Project::new("typo", &[("typo.gdl", typo)]).check();
    assert!(all(&out).contains("E0108: unknown_routine") && all(&out).contains("`STRING` has no routine or field `nope`"), "{}", all(&out));
}
