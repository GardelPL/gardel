//! `gsqlite_service` (Phase G, task G.6b, `plan/ffi/sqlite_service_plan.md` Step 2): SQLite
//! for reactive programs, as the native service `sqlite`. The check program in
//! `gsqlite_service/tests` is built in place (its `build/` is ignored by git), since a cold
//! build compiles SQLite's C. Tests that need Cargo are skipped, with a message, when it
//! cannot be started.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn gardelc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gardelc")).current_dir(dir).args(args).output().expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace('\r', "")
}

fn cargo_present(test: &str) -> bool {
    let ok = Command::new("cargo").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("{test}: skipped, `cargo` cannot be started");
    }
    ok
}

/// `gsqlite_service` alone verifies 0/0 under `--strict`; this builds no Rust.
#[test]
fn gsqlite_service_verifies_under_strict() {
    let cache = std::env::temp_dir().join(format!("gardelc_gsqlite_service_strict_{}", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .arg("--project")
        .arg(repo().join("gsqlite_service"))
        .arg("--strict")
        .output()
        .expect("gardelc runs");
    drop(fs::remove_dir_all(&cache));
    assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
}

/// What the check program prints for one run on a new database.
const FIRST_RUN: &str = "opened\nchanged 0 1 1 1\n-7 1.5\nit's 6869\nnull zürich\nerror 1\nclosed\nerror 71\n";

/// The service opens, writes in one transaction, reads every kind of value back, reports
/// SQLite's errors and a closed database by code, and keeps the rows on disk. A recorded
/// session replays with the database deleted, and a scripted run calls no service.
#[test]
fn the_service_answers_records_and_replays() {
    if !cargo_present("the_service_answers_records_and_replays") {
        return;
    }
    let dir = repo().join("gsqlite_service/tests");
    let build = gardelc(&dir, &["--project", ".", "--strict"]);
    assert!(build.status.success() && all(&build).contains("0 errors, 0 warnings"), "build failed:\n{}", all(&build));
    let exe = dir.join("build").join(format!("service_check_bin{}", std::env::consts::EXE_SUFFIX));

    let tmp = std::env::temp_dir().join(format!("gardelc_sqlite_service_{}", std::process::id()));
    drop(fs::remove_dir_all(&tmp));
    fs::create_dir_all(&tmp).expect("temporary directory");
    let db = tmp.join("check.db");
    let log = tmp.join("session.log");

    // A live run, recorded.
    let live = Command::new(&exe).arg(&db).env("GARDEL_RECORD", &log).output().expect("the check runs");
    assert_eq!((live.status.code(), stdout(&live)), (Some(0), FIRST_RUN.to_string()), "{}", all(&live));
    let text = fs::read_to_string(&log).expect("the log");
    assert!(text.contains("command Native:1:sqlite:%7B%22op%22%3A%22open%22"), "{text}");
    assert!(text.contains("event NativeReply:2:%7B%22changed%22%3A%5B0%2C1%2C1%2C1%5D%7D\n"), "{text}");
    assert!(text.contains("event NativeFailed:4:1\n") && text.contains("event NativeFailed:6:71\n"), "{text}");

    // The rows outlive the run: a second run finds the first three, then its own.
    let again = Command::new(&exe).arg(&db).output().expect("the check runs");
    let rows = "-7 1.5\nit's 6869\nnull zürich\n";
    assert_eq!(stdout(&again), format!("opened\nchanged 0 1 1 1\n{rows}{rows}error 1\nclosed\nerror 71\n"), "{}", all(&again));

    // The replay reads every reply from the log: no database is needed, and none is made.
    fs::remove_file(&db).expect("delete the database");
    let replay = Command::new(&exe).env("GARDEL_REPLAY", &log).output().expect("the replay runs");
    assert_eq!((replay.status.code(), stdout(&replay)), (Some(0), FIRST_RUN.to_string()), "{}", all(&replay));
    assert!(!db.exists(), "a replay opens no database");

    // A script gives the replies; each request is shown on standard error, and none is sent.
    let pct = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let rows_json = r#"[[{"i":"-7"},{"r":"1.5"}],[{"t":"it's"},{"b":"6869"}],[null,{"t":"zürich"}]]"#;
    let script = [
        format!("NativeReply:1:{}", pct(r#"{"db":3}"#)),
        format!("NativeReply:2:{}", pct(r#"{"changed":[0,1,1,1]}"#)),
        format!("NativeReply:3:{}", pct(rows_json)),
        "NativeFailed:4:1".to_string(),
        format!("NativeReply:5:{}", pct("{}")),
        "NativeFailed:6:71".to_string(),
    ]
    .join(" ");
    let scripted = Command::new(&exe).arg(&db).env("GARDEL_EVENTS", &script).output().expect("the scripted run");
    assert_eq!((scripted.status.code(), stdout(&scripted)), (Some(0), FIRST_RUN.to_string()), "{}", all(&scripted));
    let err = String::from_utf8_lossy(&scripted.stderr).replace('\r', "");
    assert!(err.contains("native: 1 sqlite %7B%22op%22%3A%22open%22") && err.contains("native: 6 sqlite "), "{err}");
    assert!(!db.exists(), "a scripted run opens no database");
    drop(fs::remove_dir_all(&tmp));

    // The trust report: the service and its crate, beside `gsqlite`'s, whose crate it uses.
    let report = gardelc(&dir, &["--trust-report"]);
    let text = String::from_utf8_lossy(&report.stdout).to_string();
    assert!(text.contains("  Rust crates: native/service (gsqlite_service_shim)\n"), "{text}");
    assert!(text.contains("  service sqlite  \"gsqlite_service\"  Gardel.toml:"), "{text}");
    assert!(text.contains(" rusqlite 0.") && text.contains(" libsqlite3-sys 0."), "{text}");
    assert!(text.contains("1 native service, 0 trusted clauses, 0 C files, 2 Rust crates,"), "{text}");
}
