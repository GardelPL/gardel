//! `gtrace` and `gardelc check-log` (Task H.20): a recorded event log read into its entries,
//! and properties of the run run over it. A property holds or fails over a log written by
//! hand here, a log that is not one is refused, and so is a property of a package that does
//! not depend on `gtrace`. `packages.rs` runs `grest`'s properties over a real recording.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// Properties of a client package, written with `gtrace`'s pieces.
const CLIENT: &str = r#"-- Properties of an echo server's runs.
functions ECHO_TRACE

feature {ANY}

  -- Each `Received` is answered within the next two entries of the log.
  quick(log: LIST[LOG_ENTRY]): BOOL
    do
      TRACE.answered_within(log, 2)
    end

  -- The run had two connections, and the first got back what it sent, escapes read, first.
  echoed(log: LIST[LOG_ENTRY]): BOOL
    do
      let cs = TRACE.connections(log)
      if cs.length = 2 then
        let c = cs.head
        TRACE.sent(log, c).starts_with(TRACE.received(log, c)) and
          TRACE.received(log, c).equals("hi there".to_utf8)
      else
        False
      end
    end

  -- The run was of `ECHO_SERVER`, with one argument, and ended with exit status 0.
  shape(log: LIST[LOG_ENTRY]): BOOL
    do
      if log.length >= 3 then
        ECHO_TRACE.header(log.head) and ECHO_TRACE.argument(log.tail.head) and
          ECHO_TRACE.ended(LIST_OPS.last(log))
      else
        False
      end
    end

  header(e: LOG_ENTRY): BOOL
    do
      match e
        case LogHeader(p) then p.equals("ECHO_SERVER")
        case _ then False
      end
    end

  argument(e: LOG_ENTRY): BOOL
    do
      match e
        case LogArg(a) then a.equals("x y".to_utf8)
        case _ then False
      end
    end

  ended(e: LOG_ENTRY): BOOL
    do
      match e
        case LogExit(c) then c = 0
        case _ then False
      end
    end

end
"#;

/// An echo server's run: two connections, the second answered late, then a `Close` of the
/// first followed by a `Send` on it.
const RUN: &str = "gardel-log 1 ECHO_SERVER
arg x%20y
command Listen:8888
event Accepted:1
event Received:1:hi%20there
command Send:1:hi%20there
event Connected:7:2
event Received:2:a
event Tick:1
command SetTimer:1:10
event Tick:1
command Send:2:a
command Close:1
command Send:1:late
event Closed:1
exit 0
";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn check_log(dir: &Path, log: &str, property: &str, project: &Path) -> Output {
    fs::write(dir.join("run.log"), log).expect("the log");
    Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(dir)
        .env("GARDEL_CACHE_DIR", dir.join("cache"))
        .args(["check-log", "run.log", property, "--project", &project.to_string_lossy()])
        .output()
        .expect("gardelc runs")
}

#[test]
fn properties_hold_or_fail_over_a_log() {
    let dir = Dir(std::env::temp_dir().join(format!("gardelc_gtrace_{}", std::process::id())));
    drop(fs::remove_dir_all(&dir.0));
    let client = dir.0.join("client");
    fs::create_dir_all(client.join("src")).expect("temporary directory");
    let gtrace = root().join("gtrace").canonicalize().expect("gtrace exists");
    let gtrace = gtrace.to_string_lossy().replace('\\', "/").replace("//?/", "");
    fs::write(
        client.join("Gardel.toml"),
        format!("[project]\nname = \"echo-trace\"\nversion = \"0.1.0\"\n\n[dependencies]\ngtrace = {{ path = \"{gtrace}\" }}\n"),
    )
    .expect("manifest");
    fs::write(client.join("src").join("echo_trace.gdl"), CLIENT).expect("source");

    let holds = |property: &str, project: &Path| {
        let out = check_log(&dir.0, RUN, property, project);
        assert!(out.status.success() && all(&out).contains(&format!("{property} holds")), "{}", all(&out));
    };
    let fails = |property: &str, project: &Path| {
        let out = check_log(&dir.0, RUN, property, project);
        assert_eq!(out.status.code(), Some(1), "{}", all(&out));
        assert!(all(&out).contains(&format!("{property} FAILS")), "{}", all(&out));
    };
    holds("ECHO_TRACE.echoed", &client);
    holds("ECHO_TRACE.shape", &client);
    holds("TRACE.every_request_answered", &client);
    fails("ECHO_TRACE.quick", &client);
    fails("TRACE.no_send_after_close", &root().join("gtrace"));

    // A log that is not one: no header, and a line with an escape that is not one.
    let out = check_log(&dir.0, "hello\n", "TRACE.no_send_after_close", &client);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("not a log: no gardel-log 1 header"), "{}", all(&out));
    let out = check_log(&dir.0, &RUN.replace("event Received:2:a", "event Received:2:%G1"), "TRACE.no_send_after_close", &client);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("not a log: line 8"), "{}", all(&out));

    // A package with no `gtrace`, a property that is not one, and a log that is not there.
    let out = check_log(&dir.0, RUN, "RETRY.delay", &root().join("glimit"));
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("`glimit` does not depend on gtrace"), "{}", all(&out));
    let out = check_log(&dir.0, RUN, "echo_trace", &client);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("`echo_trace` is not MODULE.routine"), "{}", all(&out));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir.0)
        .args(["check-log", "missing.log", "ECHO_TRACE.quick", "--project", &client.to_string_lossy()])
        .output()
        .expect("gardelc runs");
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("there is no log `missing.log`"), "{}", all(&out));
}
