//! `gsqlite` and `examples/sqlite_notes` (Phase G, task G.6, Step 3): SQLite through a Rust
//! shim over `rusqlite`, with the connection a foreign handle. The example is built in place
//! (its `build/` is ignored by git), since a cold build compiles SQLite's C (plan D10). Tests
//! that need Cargo are skipped, with a message, when it cannot be started.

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

fn cargo_present(test: &str) -> bool {
    let ok = Command::new("cargo").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("{test}: skipped, `cargo` cannot be started");
    }
    ok
}

/// `gsqlite` alone verifies 0/0 under `--strict`; this builds no Rust.
#[test]
fn gsqlite_verifies_under_strict() {
    let cache = std::env::temp_dir().join(format!("gardelc_gsqlite_strict_{}", std::process::id()));
    drop(fs::remove_dir_all(&cache));
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .env("GARDEL_CACHE_DIR", &cache)
        .arg("--project")
        .arg(repo().join("gsqlite"))
        .arg("--strict")
        .output()
        .expect("gardelc runs");
    drop(fs::remove_dir_all(&cache));
    assert!(out.status.success() && all(&out).contains("0 errors, 0 warnings"), "{}", all(&out));
}

/// The example verifies 0/0, adds, lists and deletes notes in a database that outlives each
/// run, stores SQL-looking text as text, and reports SQLite's errors with their code and text.
#[test]
fn sqlite_notes_keeps_notes_and_reports_errors() {
    if !cargo_present("sqlite_notes_keeps_notes_and_reports_errors") {
        return;
    }
    let dir = repo().join("examples/sqlite_notes");
    let build = gardelc(&dir, &["--project", ".", "--strict"]);
    assert!(build.status.success() && all(&build).contains("0 errors, 0 warnings"), "build failed:\n{}", all(&build));
    let exe = dir.join("build").join(format!("sqlite_notes_bin{}", std::env::consts::EXE_SUFFIX));

    let tmp = std::env::temp_dir().join(format!("gardelc_sqlite_notes_{}", std::process::id()));
    drop(fs::remove_dir_all(&tmp));
    fs::create_dir_all(&tmp).expect("temporary directory");
    let db = tmp.join("notes.db");
    let notes = |args: &[&str]| -> (Option<i32>, String) {
        let out = Command::new(&exe).arg("--db").arg(&db).args(args).output().expect("sqlite_notes runs");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).replace('\r', ""))
    };

    assert_eq!(notes(&["list"]), (Some(0), String::new()));
    assert_eq!(notes(&["add", "first note"]), (Some(0), "added 1\n".into()));
    // Bound as a parameter, never spliced: the table survives and the text is kept as it is.
    assert_eq!(notes(&["add", "'; drop table notes; --"]), (Some(0), "added 2\n".into()));
    assert_eq!(notes(&["add", "ünï\ttab"]), (Some(0), "added 3\n".into()));
    assert_eq!(notes(&["list"]), (Some(0), "1\tfirst note\n2\t'; drop table notes; --\n3\tünï\ttab\n".into()));
    assert_eq!(notes(&["delete", "1"]), (Some(0), "deleted 1\n".into()));
    assert_eq!(notes(&["delete", "9"]), (Some(1), "sqlite_notes: no note 9\n".into()));
    assert_eq!(notes(&["delete", "x"]), (Some(2), "sqlite_notes: not a note id: x\n".into()));
    // A broken constraint is `Error(OsError(19))`, with SQLite's own text from `message`.
    assert_eq!(
        notes(&["add", ""]),
        (Some(1), "sqlite_notes: error 19: CHECK constraint failed: length(text) > 0\n".into())
    );
    assert_eq!(notes(&["list"]), (Some(0), "2\t'; drop table notes; --\n3\tünï\ttab\n".into()));
    assert_eq!(notes(&[]).0, Some(2));

    // A file that is not a database: SQLite's code 26 and its text.
    fs::write(&db, "not a database ".repeat(40)).expect("write a file");
    assert_eq!(notes(&["list"]), (Some(1), "sqlite_notes: error 26: file is not a database\n".into()));
    drop(fs::remove_dir_all(&tmp));

    // The trust report: exactly the `SQLITE` routines, `DB`'s release symbol, the crate, and
    // SQLite's crates among its dependencies (also G.7's first acceptance).
    let report = gardelc(&dir, &["--trust-report"]);
    let text = String::from_utf8_lossy(&report.stdout).to_string();
    assert!(text.contains("  Rust crates: native/sqlite (gsqlite_shim)\n"), "{text}");
    assert!(text.contains("  handle DB  release \"gsqlite_release\"  src/db.gdl:8\n"), "{text}");
    for symbol in ["gsqlite_open", "gsqlite_exec", "gsqlite_query", "gsqlite_message", "gsqlite_close"] {
        assert!(text.contains(&format!("effectful  \"{symbol}\"  src/sqlite.gdl:")), "{symbol}: {text}");
    }
    assert!(text.contains(" rusqlite 0.") && text.contains(" libsqlite3-sys 0."), "{text}");
    assert!(
        text.contains("5 foreign routines (0 pure, 5 effectful), 1 handle type, 0 native services, 0 trusted clauses, 0 C files, 1 Rust crate,"),
        "{text}"
    );

    // The client's build rewrote the shim's bindings as `gsqlite` writes its own types.
    let bindings = fs::read_to_string(repo().join("gsqlite/native/sqlite/src/gardel_sqlite.rs")).expect("bindings");
    assert!(bindings.contains("/// `SQLITE.exec(db: DB, sql: STRING, params: BYTES)") && !bindings.contains("PK"), "{bindings}");
}
