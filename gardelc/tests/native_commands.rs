//! Phase G.6b (§11.6, G-D7): native commands (`COMMAND.Native` and `EVENT.NativeReply`),
//! per-service helper threads, logging, scripted runs, replay, and signature/clash checks.
//! Uses C shims only, so CI needs `gcc` alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "gardelc_native_cmd_{}_{name}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(&path).expect("temporary directory");
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.path.join(rel);
        fs::create_dir_all(p.parent().expect("a parent")).expect("parent directories");
        fs::write(&p, content).expect("fixture");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

fn gardelc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("gardelc runs")
}

fn all(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn build_project(dir: &Path) -> PathBuf {
    let out = gardelc(dir, &["--project", ".", "--strict"]);
    assert!(out.status.success(), "gardelc failed:\n{}", all(&out));
    let exe_name = format!("app_bin{}", std::env::consts::EXE_SUFFIX);
    let exe = dir.join("build").join(&exe_name);
    assert!(exe.is_file(), "expected executable at {}", exe.display());
    exe
}

const ECHO_SHIM: &str = r#"#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "gardel_ffi.h"

/* Stateful counter with no lock: G.6b guarantees one helper thread per service in FIFO order. */
static uint8_t echo_seq = 0;

int32_t gecho_service(const uint8_t *request, size_t len, gardel_bytes *reply) {
    echo_seq++;
    gardel_bytes b = gardel_ffi_bytes_new(len + 2);
    b.data[0] = (uint8_t)('0' + echo_seq);
    b.data[1] = ':';
    if (len > 0) memcpy(b.data + 2, request, len);
    *reply = b;
    return GARDEL_FFI_OK;
}
"#;

const ECHO_APP: &str = r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(
        0,
        LIST.empty
          .prepend(Native(3, "echo", BYTES.empty))
          .prepend(Native(2, "echo", "world".to_utf8))
          .prepend(Native(1, "echo", "hello".to_utf8))
      )
    end

  step(got: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case NativeReply(tag, res) then
          let line = match res
            case Ok(bs) then
              match STRING.from_utf8(bs)
                case Ok(s) then
                  if s.byte_length <= 1000 then
                    NUMBER_TEXT.nat_to_text(tag).concat("=").concat(s)
                  else
                    "too_long"
                  end
                case Error(_) then "bad_utf8"
              end
            case Error(err) then "err"
          end
          let next = if got < 1000 then got + 1 else got end
          if next >= 3 then
            Stop(0, LIST.empty.prepend(Print(line)))
          else
            Continue(next, LIST.empty.prepend(Print(line)))
          end
        case _ then Continue(got, LIST.empty)
      end
    end

end
"#;

/// Live C echo service verifies under `--strict`, runs on its dedicated helper thread,
/// preserves FIFO order across stateful calls, and handles empty requests.
#[test]
fn echo_service_verifies_and_runs_in_fifo_order() {
    let d = Dir::new("echo_fifo");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/echo.c\"]\n\n[native.services]\necho = \"gecho_service\"\n",
    );
    d.write("native/echo.c", ECHO_SHIM);
    d.write("src/app.gdl", ECHO_APP);

    let exe = build_project(&d.path);
    let run = Command::new(&exe).output().expect("run echo app");
    assert!(run.status.success(), "{}", all(&run));
    let stdout = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert_eq!(stdout, "1=1:hello\n2=2:world\n3=3:\n");
}

const SLEEP_SHIM: &str = r#"#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "gardel_ffi.h"

#ifdef _WIN32
__declspec(dllimport) void __stdcall Sleep(unsigned long ms);
static void wait_ms(unsigned long ms) { Sleep(ms); }
#else
#include <time.h>
static void wait_ms(unsigned long ms) {
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000u);
    ts.tv_nsec = (long)(ms % 1000u) * 1000000L;
    nanosleep(&ts, NULL);
}
#endif

int32_t gsleep_service(const uint8_t *request, size_t len, gardel_bytes *reply) {
    (void)request;
    (void)len;
    wait_ms(500);
    gardel_bytes b = gardel_ffi_bytes_new(5);
    memcpy(b.data, "awake", 5);
    *reply = b;
    return GARDEL_FFI_OK;
}
"#;

/// A sleeping native service runs on a helper thread and does not block timers.
#[test]
fn slow_service_does_not_block_timers() {
    let d = Dir::new("nonblocking");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/sleep.c\"]\n\n[native.services]\nsleeper = \"gsleep_service\"\n",
    );
    d.write("native/sleep.c", SLEEP_SHIM);
    d.write(
        "src/app.gdl",
        r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(
        0,
        LIST.empty
          .prepend(SetTimer(1, 50))
          .prepend(Native(1, "sleeper", BYTES.empty))
      )
    end

  step(ticks: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case Tick(_) then
          let next = if ticks < 1000000 then ticks + 1 else ticks end
          Continue(next, LIST.empty.prepend(SetTimer(1, 50)))
        case NativeReply(tag, res) then
          let ok = match res
            case Ok(bs) then
              match STRING.from_utf8(bs)
                case Ok(s) then if s.byte_length <= 100 then s else "long" end
                case Error(_) then "bad"
              end
            case Error(_) then "err"
          end
          Stop(0, LIST.empty.prepend(Print(ok.concat(":").concat(NUMBER_TEXT.nat_to_text(ticks)))))
        case _ then Continue(ticks, LIST.empty)
      end
    end

end
"#,
    );

    let exe = build_project(&d.path);
    let run = Command::new(&exe).output().expect("run nonblocking app");
    assert!(run.status.success(), "{}", all(&run));
    let out = String::from_utf8_lossy(&run.stdout).trim().to_string();
    let ticks: u64 = out
        .strip_prefix("awake:")
        .expect(&out)
        .parse()
        .expect(&out);
    assert!(ticks >= 3, "expected timers to fire during 500ms sleep, got {ticks} ticks ({out})");
}

const ERR_AND_STOP_SHIM: &str = r#"#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include "gardel_ffi.h"

#ifdef _WIN32
__declspec(dllimport) void __stdcall Sleep(unsigned long ms);
static void wait_ms(unsigned long ms) { Sleep(ms); }
#else
#include <time.h>
static void wait_ms(unsigned long ms) {
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000u);
    ts.tv_nsec = (long)(ms % 1000u) * 1000000L;
    nanosleep(&ts, NULL);
}
#endif

int32_t gfail_service(const uint8_t *request, size_t len, gardel_bytes *reply) {
    (void)request;
    (void)len;
    /* Deliberately leave junk in *reply: host must ignore it on non-zero status. */
    reply->data = (uint8_t *)(uintptr_t)0xDEAD;
    reply->len = 9999;
    reply->owner = (void *)(uintptr_t)0xBEEF;
    return 5;
}

int32_t ghung_service(const uint8_t *request, size_t len, gardel_bytes *reply) {
    (void)request;
    (void)len;
    (void)reply;
    wait_ms(5000);
    return 0;
}

int32_t gnever_after_stop(const uint8_t *request, size_t len, gardel_bytes *reply) {
    (void)request;
    (void)len;
    (void)reply;
    abort();
}
"#;

/// Unknown service gives `OsError(2)`, non-zero status gives `OsError(status)` without
/// touching `reply`, `Stop` bounds its wait to ~1 s even with a 5 s in-flight service,
/// and a `Native` command in `Stop.cmds` never invokes the C service.
#[test]
fn error_paths_and_stop_timeout_work_cleanly() {
    let d = Dir::new("errors_stop");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/err.c\"]\n\n[native.services]\nfailer = \"gfail_service\"\nhung = \"ghung_service\"\nnever = \"gnever_after_stop\"\n",
    );
    d.write("native/err.c", ERR_AND_STOP_SHIM);
    d.write(
        "src/app.gdl",
        r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(
        0,
        LIST.empty
          .prepend(Native(2, "failer", BYTES.empty))
          .prepend(Native(1, "missing", BYTES.empty))
      )
    end

  step(seen: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case NativeReply(tag, res) then
          let line = match res
            case Ok(_) then "unexpected_ok"
            case Error(err) then
              match err
                case OsError(code) then NUMBER_TEXT.nat_to_text(tag).concat(":err:").concat(NUMBER_TEXT.i64_to_text(code))
                case _ then "other_err"
              end
          end
          let next = if seen < 1000 then seen + 1 else seen end
          if next = 2 then
            Continue(
              next,
              LIST.empty
                .prepend(SetTimer(1, 50))
                .prepend(Native(3, "hung", BYTES.empty))
                .prepend(Print(line))
            )
          else
            Continue(next, LIST.empty.prepend(Print(line)))
          end
        case Tick(_) then
          Stop(0, LIST.empty.prepend(Native(4, "never", BYTES.empty)))
        case _ then Continue(seen, LIST.empty)
      end
    end

end
"#,
    );

    let exe = build_project(&d.path);
    let t0 = Instant::now();
    let run = Command::new(&exe).output().expect("run errors app");
    let elapsed = t0.elapsed();
    assert!(run.status.success(), "{}", all(&run));
    let stdout = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert!(stdout.contains("1:err:2\n"), "{stdout}");
    assert!(stdout.contains("2:err:5\n"), "{stdout}");
    let secs = elapsed.as_secs_f64();
    assert!(
        (0.9..2.2).contains(&secs),
        "Stop should wait ~1 s for in-flight service (not exit early or wait 5 s); took {secs:.2}s"
    );
}

/// Scripted runs and log replays never call any C service symbol.
#[test]
fn scripted_run_and_record_replay_never_call_service() {
    let d = Dir::new("script_replay");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/echo.c\"]\n\n[native.services]\necho = \"gecho_service\"\n",
    );
    d.write("native/echo.c", ECHO_SHIM);
    d.write("src/app.gdl", ECHO_APP);

    let exe = build_project(&d.path);

    // 1. Live recording.
    let log_path = d.path.join("session.log");
    let rec = Command::new(&exe)
        .env("GARDEL_RECORD", &log_path)
        .output()
        .expect("record live run");
    assert!(rec.status.success(), "{}", all(&rec));
    let live_out = String::from_utf8_lossy(&rec.stdout).replace("\r\n", "\n");
    assert_eq!(live_out, "1=1:hello\n2=2:world\n3=3:\n");

    let log_text = fs::read_to_string(&log_path).expect("read recorded log");
    assert!(log_text.contains("command Native:1:echo:hello\n"), "{log_text}");
    assert!(log_text.contains("event NativeReply:1:1%3Ahello\n"), "{log_text}");

    // 2. Replace the C service with one that calls abort() if ever invoked, rebuild,
    //    and verify both GARDEL_EVENTS (script) and GARDEL_REPLAY succeed without calling it.
    d.write(
        "native/echo.c",
        "#include <stdint.h>\n#include <stddef.h>\n#include <stdlib.h>\n#include \"gardel_ffi.h\"\nint32_t gecho_service(const uint8_t *r, size_t n, gardel_bytes *out) { (void)r; (void)n; (void)out; abort(); }\n",
    );
    let exe_abort = build_project(&d.path);

    let replay = Command::new(&exe_abort)
        .env("GARDEL_REPLAY", &log_path)
        .output()
        .expect("replay run");
    assert!(replay.status.success(), "replay failed:\n{}", all(&replay));
    assert_eq!(
        String::from_utf8_lossy(&replay.stdout).replace("\r\n", "\n"),
        live_out
    );

    let scripted = Command::new(&exe_abort)
        .env(
            "GARDEL_EVENTS",
            "NativeReply:1:hi%20there NativeFailed:2:5 NativeReply:3:done",
        )
        .output()
        .expect("scripted run");
    assert!(scripted.status.success(), "scripted failed:\n{}", all(&scripted));
    assert_eq!(
        String::from_utf8_lossy(&scripted.stdout).replace("\r\n", "\n"),
        "1=hi there\nerr\n3=done\n"
    );
    let stderr = String::from_utf8_lossy(&scripted.stderr).replace("\r\n", "\n");
    assert!(stderr.contains("native: 1 echo hello\n"), "{stderr}");
}

/// Cross-thread allocation via `gardel_ffi_bytes_new` on the helper thread and freeing
/// on the main event-loop thread over 200 replies (small and large buffers).
#[test]
fn cross_thread_alloc_and_free_stress() {
    let d = Dir::new("alloc_stress");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/stress.c\"]\n\n[native.services]\nbuf = \"gbuf_service\"\n",
    );
    d.write(
        "native/stress.c",
        r#"#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "gardel_ffi.h"

int32_t gbuf_service(const uint8_t *request, size_t len, gardel_bytes *reply) {
    (void)request;
    size_t sz = (len % 2 == 0) ? 64u : 4096u;
    gardel_bytes b = gardel_ffi_bytes_new(sz);
    memset(b.data, (int)('A' + (len % 26)), sz);
    *reply = b;
    return GARDEL_FFI_OK;
}
"#,
    );
    d.write(
        "src/app.gdl",
        r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(0, LIST.empty.prepend(Native(1, "buf", "x".to_utf8)))
    end

  step(done: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case NativeReply(tag, res) then
          let ok_len = match res
            case Ok(bs) then bs.length
            case Error(_) then 0
          end
          let next = if done < 1000 then done + 1 else done end
          if ok_len = 0 then
            Stop(1, LIST.empty)
          else
            if next >= 200 then
              Stop(0, LIST.empty.prepend(Print(NUMBER_TEXT.nat_to_text(next))))
            else
              let payload = if next % 2 = 0 then "xx".to_utf8 else "x".to_utf8 end
              Continue(next, LIST.empty.prepend(Native(next + 1, "buf", payload)))
            end
          end
        case _ then Continue(done, LIST.empty)
      end
    end

end
"#,
    );

    let exe = build_project(&d.path);
    let run = Command::new(&exe).output().expect("run stress app");
    assert!(run.status.success(), "{}", all(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "200");
}

/// A C service shim with the wrong signature fails `gcc` with `E0401` via `-include build/gardel_ffi.h`,
/// and a `foreign "C"` routine reusing a service symbol fails with `E0504`.
#[test]
fn signature_mismatch_is_e0401_and_symbol_clash_is_e0504() {
    let d = Dir::new("sig_clash");
    d.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/bad.c\"]\n\n[native.services]\nbad = \"gbad_service\"\n",
    );
    d.write("native/bad.c", "void gbad_service(void) {}\n");
    d.write("src/app.gdl", ECHO_APP);

    let out = gardelc(&d.path, &["--project", "."]);
    assert!(!out.status.success(), "mismatched service signature must fail build");
    let text = all(&out);
    assert!(text.contains("E0401"), "{text}");

    // E0504: foreign "C" routine using the same C symbol as a [native.services] entry.
    let d2 = Dir::new("sym_clash");
    d2.write(
        "Gardel.toml",
        "[project]\nname = \"app\"\nversion = \"0.1.0\"\n\n[native.services]\necho = \"shared_sym\"\n",
    );
    d2.write(
        "src/lib.gdl",
        "functions LIB\n\nfeature {ANY}\n\n  f(x: U64): U64\n    foreign \"C\" \"shared_sym\"\n    end\n\nend\n",
    );
    let out2 = gardelc(&d2.path, &["--project", ".", "--inspect", "--no-verify"]);
    assert!(!out2.status.success(), "symbol clash with service must fail");
    let text2 = all(&out2);
    assert!(text2.contains("E0504"), "{text2}");
}

/// A dependency package declaring `[native.services]` links into its reactive client.
#[test]
fn dependency_native_service_links_into_client() {
    let d = Dir::new("dep_svc");
    d.write(
        "svc-pkg/Gardel.toml",
        "[project]\nname = \"svc-pkg\"\nversion = \"0.1.0\"\n\n[native]\nc = [\"native/echo.c\"]\n\n[native.services]\necho = \"gecho_service\"\n",
    );
    d.write("svc-pkg/native/echo.c", ECHO_SHIM);
    d.write(
        "svc-pkg/src/echo_api.gdl",
        "functions ECHO_API\n\nfeature {ANY}\n\n  call(tag: NAT, text: STRING): COMMAND\n    do\n      Native(tag, \"echo\", text.to_utf8)\n    end\n\nend\n",
    );
    d.write(
        "client/Gardel.toml",
        "[project]\nname = \"client\"\nversion = \"0.1.0\"\n\n[dependencies]\n\"svc-pkg\" = { path = \"../svc-pkg\" }\n",
    );
    d.write(
        "client/src/app.gdl",
        r#"reactive program APP

feature {ANY}

  init(args: SEQ[STRING]): STEP[NAT]
    do
      Continue(0, LIST.empty.prepend(ECHO_API.call(1, "from-dep")))
    end

  step(s: NAT, e: EVENT): STEP[NAT]
    do
      match e
        case Shutdown then Stop(0, LIST.empty)
        case NativeReply(_, res) then
          let msg = match res
            case Ok(bs) then
              match STRING.from_utf8(bs)
                case Ok(t) then t
                case Error(_) then "bad"
              end
            case Error(_) then "err"
          end
          Stop(0, LIST.empty.prepend(Print(msg)))
        case _ then Continue(s, LIST.empty)
      end
    end

end
"#,
    );

    let exe = build_project(&d.path.join("client"));
    let run = Command::new(&exe).output().expect("run client");
    assert!(run.status.success(), "{}", all(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "1:from-dep");
}
