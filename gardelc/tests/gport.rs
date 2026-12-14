//! `gport` (Task G.8, `plan/ffi/ports.md`): a worker process spoken to in JSON lines. It
//! verifies under `--strict`; a client proves what its contracts promise (the lines rejoin
//! into the bytes they came from, an asked request waits, an answered one does not) and cannot
//! prove more; and a program over `PORTS`, driven by scripts, reads replies split across
//! chunks and out of order, and fails every waiting request when the worker breaks the format
//! or ends.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace('\r', "")
}

fn assert_ok(out: &Output) {
    assert!(out.status.success() && all(out).contains("0 errors, 0 warnings"), "{}", all(out));
}

/// A path for a `Gardel.toml`, with forward slashes.
fn toml_path(p: &Path) -> String {
    p.canonicalize().expect("the path exists").to_string_lossy().replace('\\', "/").replace("//?/", "")
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("gardelc_gport_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).expect("temporary directory");
        Self(dir)
    }

    fn gardelc(&self, project: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_gardelc"))
            .current_dir(&self.0)
            .env("GARDEL_CACHE_DIR", self.0.join("cache"))
            .args(["--project", &project.to_string_lossy(), "--strict"])
            .output()
            .expect("gardelc runs")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[test]
fn gport_verifies_under_strict() {
    let dir = Dir::new("strict");
    assert_ok(&dir.gardelc(&root().join("gport")));
}

/// A client of `gport`, with a routine for each of `claims`, which ensures it.
fn client(dir: &Dir, claims: &[(&str, &str)]) -> PathBuf {
    let project = dir.0.join("client");
    fs::create_dir_all(project.join("src")).expect("source directory");
    fs::write(
        project.join("Gardel.toml"),
        format!(
            "[project]\nname = \"port-client\"\nversion = \"0.1.0\"\n\n[dependencies]\ngport = {{ path = \"{}\" }}\ngjson = {{ path = \"{}\" }}\n",
            toml_path(&root().join("gport")),
            toml_path(&root().join("gjson"))
        ),
    )
    .expect("manifest");
    let routines: Vec<String> = claims
        .iter()
        .map(|(tag, claim)| {
            format!("  {tag}_holds(l: LINES, p: PORT, data: BYTES, body: JSON, id: NAT, c: I64): BOOL\n    do\n      True\n    ensure\n      {tag}: {claim}\n    end\n")
        })
        .collect();
    fs::write(project.join("src/client.gdl"), format!("functions CLIENT\n\nfeature {{ANY}}\n\n{}\nend\n", routines.join("\n"))).expect("client");
    project
}

/// What `LINES` and `PORTS` promise, proven by a client through their contracts alone.
#[test]
fn a_client_proves_what_a_port_promises() {
    let dir = Dir::new("facts");
    let project = client(
        &dir,
        &[
            (
                "rejoined",
                "(match l.feed(data) case Fed(ls, r) then LINE_TEXT.joined(ls, r.model) = l.rest.model.append(data.model) case Overlong then True end)",
            ),
            ("plain", "(match l.feed(data) case Fed(ls, r) then LINE_TEXT.all_plain(ls) and LINE_TEXT.plain(r) case Overlong then True end)"),
            ("asked_waits", "(match PORTS.ask(p, body) case Asked(q, i, cmd) then q.is_waiting(i) case Unsendable(e) then True end)"),
            ("answered_gone", "not p.ending(id).is_waiting(id)"),
            ("closed_refuses", "p.is_broken implies (match PORTS.ask(p, body) case Asked(q, i, cmd) then False case Unsendable(e) then True end)"),
            ("output_bounded", "PORTS.output(p, data).port.count <= p.count"),
            ("exit_fails_all", "PORTS.exited(p, c).port.count = 0"),
        ],
    );
    assert_ok(&dir.gardelc(&project));
}

#[test]
fn a_claim_past_what_a_port_promises_does_not_verify() {
    let lies = [
        // A chunk may end in the middle of a line.
        ("claim_every_chunk", "(match l.feed(data) case Fed(ls, r) then ls.length > 0 case Overlong then True end)"),
        // A port with no worker, or 64 requests waiting, sends nothing.
        ("claim_always_sent", "(match PORTS.ask(p, body) case Asked(q, i, cmd) then True case Unsendable(e) then False end)"),
        // An answer takes its own request out, not the others.
        ("claim_one_left", "p.ending(id).count = p.count"),
        // A worker may write a line that is not a reply.
        ("claim_never_broken", "not PORTS.output(p, data).port.is_broken"),
    ];
    let dir = Dir::new("lies");
    let out = dir.gardelc(&client(&dir, &lies));
    assert!(!out.status.success(), "the lies must fail:\n{}", all(&out));
    for (tag, _) in lies {
        assert!(all(&out).contains(&format!("condition `{tag}` failed")), "{tag} must be refused:\n{}", all(&out));
    }
}

fn pct(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `port_check` driven by `events`, a script of what the worker does; nothing is started.
fn scripted(exe: &Path, events: &[String], args: &[&str]) -> Output {
    Command::new(exe).args(args).env("GARDEL_EVENTS", events.join(" ")).output().expect("port_check runs")
}

/// The worker's process starts, as process 7, then writes `chunks`, then exits with `code`.
fn worker(chunks: &[&str], code: i64) -> Vec<String> {
    let mut events = vec!["ProcessStarted:1:7".to_string()];
    events.extend(chunks.iter().map(|c| format!("ProcessOutput:7:{}", pct(c))));
    events.push(format!("ProcessExited:7:{code}"));
    events
}

/// The program asks three requests of a worker and prints the answers. Replies come split
/// across chunks, with Windows line ends, out of order, and as an `error`; a line that is not
/// a reply, a reply to an id never asked, a line past the limit and an exit while requests
/// wait each fail every waiting request, and a broken port sends nothing more.
#[test]
fn a_port_reads_replies_and_fails_waiting_requests() {
    // gardelc builds into `build` under its working directory, the temporary one.
    let tmp = Dir::new("check");
    assert_ok(&tmp.gardelc(&root().join("gport/tests")));
    let exe = tmp.0.join("build").join(format!("port_check_bin{EXE}"));
    assert!(exe.exists(), "no binary at {}", exe.display());

    let out = scripted(&exe, &worker(&[r#"{"id":2,"ok":"tw"#, "o\"}\r\n{\"id\":1,\"ok\":1}\n{\"id\":3,\"err", "or\":\"no\"}\n"], 0), &[]);
    assert_eq!((out.status.code(), stdout(&out)), (Some(0), "ok 2 \"two\"\nok 1 1\nerror 3 refused no\nexited 0\nthen: closed\n".to_string()), "{}", all(&out));
    // The requests, one line each, in the order asked; a script starts no worker.
    let err = String::from_utf8_lossy(&out.stderr).replace('\r', "");
    let asked = ["{\"body\":1,\"id\":1}\n", "{\"body\":\"two\",\"id\":2}\n", "{\"body\":3,\"id\":3}\n"].map(|r| format!("proc: WriteProcess 7 {}\n", pct(r)));
    assert!(err.contains(&asked.concat()), "{err}");

    let cases: [(&str, Vec<String>, &[&str], &str); 4] = [
        ("not a reply", worker(&["{\"id\":1,\"ok\":1}\nnonsense\n{\"id\":2,\"ok\":2}\n"], 0), &[], "ok 1 1\nerror 2 malformed\nerror 3 malformed\nexited 0\n"),
        ("an id never asked", worker(&["{\"id\":9,\"ok\":0}\n"], 0), &[], "error 1 unknown 9\nerror 2 unknown 9\nerror 3 unknown 9\nexited 0\n"),
        ("an exit while requests wait", worker(&["{\"id\":3,\"ok\":[3]}\n"], 1), &[], "ok 3 [3]\nerror 1 exited 1\nerror 2 exited 1\nexited 1\n"),
        ("a line past 64 bytes", worker(&[&format!("{{\"id\":1,\"ok\":\"{}", "x".repeat(40)), &"y".repeat(40)], 0), &["small"], "error 1 too long\nerror 2 too long\nerror 3 too long\nexited 0\n"),
    ];
    for (what, events, args, expected) in cases {
        let out = scripted(&exe, &events, args);
        assert_eq!((out.status.code(), stdout(&out)), (Some(0), format!("{expected}then: closed\n")), "{what}: {}", all(&out));
    }

    let failed = scripted(&exe, &["ProcessFailed:1:2".to_string()], &[]);
    assert_eq!((failed.status.code(), stdout(&failed)), (Some(3), "failed\n".to_string()), "{}", all(&failed));
}
