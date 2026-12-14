//! `examples/port_echo` (Task G.8, `plan/ffi/ports.md` P7 and P9): a reactive program that
//! drives a Python worker through `gport`. It verifies under `--strict`; it echoes lines
//! through a live Python, recorded; the recording replays with the interpreter renamed to one
//! that does not exist, since a replay starts no process; and a missing worker file or a
//! missing interpreter stops it with 1 and the reason.

use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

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

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace('\r', "")
}

/// As the event log writes a word: ASCII letters and digits as they are, any other byte as
/// `%XX`.
fn pct(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// The first of `python3` and `python` that runs `--version`. On Windows `python3` may be the
/// Store's alias, which does not.
fn python() -> String {
    for name in ["python3", "python"] {
        let ok = Command::new(name).arg("--version").stdin(Stdio::null()).output().is_ok_and(|o| o.status.success());
        if ok {
            return name.to_string();
        }
    }
    panic!("this test needs Python: neither `python3 --version` nor `python --version` runs");
}

/// `bin` with `args` and `env`, run in `examples/port_echo`, `input` on its standard input.
/// It must end within a minute.
fn run(bin: &Path, args: &[&str], env: &[(&str, &Path)], input: &str) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args).current_dir(root().join("examples/port_echo"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("port_echo runs");
    let mut stdin = child.stdin.take().expect("its input");
    let text = input.to_string();
    // The program may stop before it reads it all; a write that fails then is no error.
    let writer = std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().expect("a wait") {
            break st;
        }
        if start.elapsed() > Duration::from_secs(60) {
            drop(child.kill());
            let st = child.wait().expect("it ends");
            let got = Output { status: st, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() };
            panic!("port_echo did not end within a minute:\n{}", all(&got));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(writer.join());
    Output { status, stdout: out.join().expect("its output"), stderr: err.join().expect("its errors") }
}

fn drain<R: std::io::Read + Send + 'static>(r: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = r {
            drop(r.read_to_end(&mut buf));
        }
        buf
    })
}

/// The program echoes 100 lines through Python, more than the 64 requests that may wait at
/// once, with an empty line and one that is not ASCII among them; the run is recorded and
/// replayed with no Python at all. A missing worker file is the worker's own error, and a
/// missing interpreter cannot start; both stop it with 1 and the hint about Python.
#[test]
fn port_echo_talks_to_python_and_replays_without_it() {
    let dir = Dir(std::env::temp_dir().join(format!("gardelc_port_echo_{}", std::process::id())));
    drop(fs::remove_dir_all(&dir.0));
    fs::create_dir_all(&dir.0).expect("temporary directory");
    let build = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir.0)
        .env("GARDEL_CACHE_DIR", dir.0.join("cache"))
        .args(["--project", &root().join("examples/port_echo").to_string_lossy(), "--strict"])
        .output()
        .expect("gardelc runs");
    assert!(build.status.success() && all(&build).contains("0 errors, 0 warnings"), "{}", all(&build));
    // gardelc builds into `build` under its working directory.
    let bin = dir.0.join(format!("build/port_echo_bin{EXE}"));
    assert!(bin.exists(), "no binary at {}", bin.display());

    let py = python();
    let mut texts: Vec<String> = (1..=98).map(|i| format!("line {i}")).collect();
    texts.insert(10, String::new());
    texts.insert(50, "ñandú".to_string());
    let (mut input, mut expected) = (String::new(), String::new());
    for t in &texts {
        writeln!(input, "{t}").expect("a string takes it");
        writeln!(expected, "{{\"echo\":\"{t}\",\"length\":{}}}", t.chars().count()).expect("a string takes it");
    }

    let log = dir.0.join("run.log");
    let live = run(&bin, &[&py], &[("GARDEL_RECORD", &log)], &input);
    assert_eq!((live.status.code(), stdout(&live)), (Some(0), expected.clone()), "{}", stderr(&live));

    // The replay takes its arguments from the log: with the interpreter's name changed in the
    // argument and in the `RunProcess` that names it, the same output comes, though no
    // process could start.
    let text = fs::read_to_string(&log).expect("the log");
    let (arg, run_line) = (format!("arg {}\n", pct(&py)), format!("command RunProcess:1:{}:", pct(&py)));
    assert!(text.contains(&arg) && text.contains(&run_line), "{text}");
    let gone = "gardel-no-such-python";
    let renamed = text.replace(&arg, &format!("arg {}\n", pct(gone))).replace(&run_line, &format!("command RunProcess:1:{}:", pct(gone)));
    let replay_log = dir.0.join("renamed.log");
    fs::write(&replay_log, renamed).expect("the renamed log");
    let again = run(&bin, &[], &[("GARDEL_REPLAY", &replay_log)], "");
    assert_eq!((again.status.code(), stdout(&again)), (Some(0), expected), "{}", stderr(&again));
    assert!(stderr(&again).contains(&format!("proc: RunProcess 1 {} %2Du worker%2Epy", pct(gone))), "{}", stderr(&again));

    let hint = "is Python installed? give its name as the first argument";
    let missing = dir.0.join("missing.py");
    let no_worker = run(&bin, &[&py, &missing.to_string_lossy()], &[], "x\n");
    let err = stderr(&no_worker);
    assert_eq!(no_worker.status.code(), Some(1), "{}", all(&no_worker));
    assert!(err.contains("warn: worker: ") && err.contains("can't open file") && err.contains(hint), "{err}");

    let no_python = run(&bin, &[gone], &[], "x\n");
    assert_eq!(no_python.status.code(), Some(1), "{}", all(&no_python));
    assert!(stderr(&no_python).contains(&format!("severe: cannot start the worker: {hint}")), "{}", all(&no_python));
}
