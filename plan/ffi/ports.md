# Phase G.8: Worker Processes (Ports), Detailed Plan

**Status:** Decisions P1 to P9 approved by the user (2026-12-14). Done (2026-12-15): Steps 1 to 3 on Windows, Step 4 on Windows and Linux, with ASan.

**Scope.** G.8 in [`ffi_plan.md`](ffi_plan.md) (§1.5): a reactive program drives a worker process written in any language, through its standard input and output, and the bytes it gets back enter through a gateway, as untrusted input. `examples/port_echo` drives a Python worker.

**Acceptance:** `gport` and `port_echo` verify 0/0 under `--strict`; `port_echo` answers through a live Python worker on Windows and on Linux; a recorded session replays exactly with no Python; a worker that crashes, writes a line out of format or answers an id never asked fails every waiting request with an error the program sees, never a crash of the program.

---

## 1. What exists today

Read from the code on 2026-12-14:

| Area | Today | What G.8 adds |
| :--- | :--- | :--- |
| Processes (F.11a) | `RunProcess(tag, program, args, dir)` → `ProcessStarted(tag, proc)` or `ProcessFailed(tag, err)`; then `ProcessOutput(proc, data)`, `ProcessErrorOutput(proc, data)` and, last, `ProcessExited(proc, code)`. `WriteProcess(proc, data)`, `CloseInput(proc)`, `StopProcess(proc)` (kills the process tree: a job object on Windows, a process group on POSIX). No shell; `PATH` lookup; blocking work on helper threads; a child that writes without end waits once 8 MiB are queued; what is written to a child that no longer reads is dropped. Script, log and replay forms for all of it (a replay starts no process). `PROC_ID` is a handle like `CONN_ID`. `tests/files_procs.rs` on Windows and Linux. | Nothing in the host. §1.5's `Spawn`, `Spawned`, `SpawnFailed`, `Exited` over `CONN_ID` are these commands under other names (P1). |
| Framing | `ProcessOutput` chunks are cut wherever the pipe cuts them. `BYTES` has `index_of_byte`, `slice`, `concat`. No package splits a stream into lines. | A proven line splitter (P3). |
| `gjson` | `JSON.parse(b): RESULT[JSON_ERROR, JSON]` (at most 4 MiB, bounded depth), `field`, `as_int`, `to_bytes`. The writer is compact and escapes control characters, so its output holds no line break, but no contract says so. | Requests and replies are JSON lines (P2). |
| Python | Windows (this machine): `python` 3.12 runs; `python3` is the Microsoft Store alias, which starts, prints a hint and exits with 49. Linux image `gardel-linux`: `python3` 3.12 only, no `python`. | The interpreter is a parameter (P7). |

---

## 2. Decisions (approved 2026-12-14)

| # | Question | Proposal |
| :--- | :--- | :--- |
| P1 | **New commands or F.11a's** | No new commands. A worker is a `RunProcess` child; `WriteProcess` sends, `ProcessOutput` receives, `CloseInput` asks it to end, `StopProcess` kills it, `ProcessExited` reports its end. They are logged, scripted and replayed already, and tested on both platforms. `ffi_plan.md` §1.5 is rewritten to say so. *Alternative:* §1.5's `Spawn`/`Spawned`/`Exited` over `CONN_ID`, so a worker reads like a socket: two names for one thing, and a breaking change to every `match` on `COMMAND`/`EVENT` with no `case _`. |
| P2 | **The wire format** | JSON lines: one JSON value per line, UTF-8, ended by `\n`; a `\r` before the `\n` is dropped, because Python's text-mode standard output on Windows writes `\r\n`. A request is `{"id":n,"body":<json>}`; a reply is `{"id":n,"ok":<json>}` or `{"id":n,"error":"<text>"}`. Ids are the port's, from 1, wrapping at 1e9. The worker may answer in any order. Binary data goes as base64 inside the JSON. *Alternative:* length-prefixed frames (as LSP's `Content-Length`): binary-safe, but harder to write by hand in a worker, and `\r\n` translation would break them on Windows. |
| P3 | **Lines, proven** | `LINES` (in `gport`): the bytes of an unfinished line and a limit. `feed(data)` returns the complete lines and the new state, or `TooLong` when the unfinished part would pass the limit. Proven: the lines, each with its `\n` put back, followed by the rest, are exactly the old rest followed by `data`; no line and no rest holds a `\n`; the rest stays within the limit. The `\r` rule of P2 is applied after, outside this proof. |
| P4 | **The port** | `PORT` (in `gport`), a value the program keeps in its state: the child (`OPTION[PROC_ID]`), its `LINES`, the ids waiting (at most 64) and the next id. `PORT.start(tag, program, args, dir)` gives the `RunProcess`; `started(p)` keeps the child; `ask(body)` gives the new port, the id, and the `WriteProcess` (requires room and a started child); `output(data)` gives the new port and the replies it completes, each `PortReply(id, RESULT[PORT_ERROR, JSON])`; `exited(code)` fails every waiting id; `close` gives `CloseInput`. An id is removed when answered, so each is answered at most once. All pure functions; no foreign code, no trusted clause. |
| P5 | **Failures** | A port is `Broken(reason)` after: a line that is not JSON or not a reply of P2's shape, an id that is not waiting, a line over the limit (P8), or the child's exit while ids wait. Breaking fails every waiting id with `PORT_ERROR` (`Malformed`, `Unknown(id)`, `TooLong`, `Exited(code)`), and the port then refuses `ask` (it gives `StopProcess` and the program decides). An `error` reply fails one id and keeps the port. Standard error is not read by `PORT`; the program logs `ProcessErrorOutput` if it wants (`port_echo` does, at `Warning`). No restart in the library: a program that wants one starts a new port. |
| P6 | **Encoding a request** | `ask` writes `JSON.to_bytes` of the request and a `\n`. Since `gjson` does not prove its output has no line break, `ask` checks it with `index_of_byte(10)` and refuses the request (`Malformed`) if it does; the check never fires with today's writer. *Alternative:* give `JSON.to_bytes` an `ensure` that no byte is 10: a proof over `JSON_WRITER`, more proof time in `gjson`, all clients re-verified. |
| P7 | **`examples/port_echo`** | A reactive program: `port_echo [<python> [<worker>]]`, defaults `python3` and `worker.py`. It starts `<python> -u <worker>` (unbuffered, so replies are not held in Python's buffer), reads standard input line by line (`ReadLine`), asks the worker `{"text":...}` for each line, and prints each reply as it comes (`worker.py` answers `{"echo":..., "length": n}`). At the end of input it closes the worker's input and stops with exit 0 once the worker has exited with 0 and nothing waits. A broken port, a failed start or an exit with ids waiting prints why on standard error and stops with exit 1; a worker that ends before its first reply adds "is Python installed? give its name as the first argument" (the Windows Store alias starts, prints to standard error and exits with 49 or 9009). `worker.py` is about 20 lines of standard library. |
| P8 | **Limits** | A line is at most 1 MiB (`LINES`' limit, fixed in `PORT.start`; `JSON.parse` takes up to 4 MiB). At most 64 ids wait; `ask` requires room, as `grest`'s waits do. The host already bounds the output queue at 8 MiB. |
| P9 | **Tests** | `tests/gport.rs`: `gport` under `--strict`; a client that proves `LINES`' law and `PORT`'s "answered at most once" through the contracts; a scripted program (`GARDEL_EVENTS`) over `PORT` with a reply split across chunks, two replies in one chunk, `\r\n`, replies out of order, an `error` reply, a line not JSON, an unknown id, a line over the limit, and an exit while ids wait. `tests/port_echo.rs`: `port_echo` under `--strict`; a live run with Python (`python3` on Linux, `python` on Windows: the test uses the first that runs `--version`; if neither does, it fails and says so), recorded; the recording replayed with the interpreter's name changed to one that does not exist (a replay starts no process); a missing worker file (exit 1, the worker's own error). No `[native]` section, so the trust report is unchanged and CI needs only `gcc` and Python. |

---

## 3. Steps

Each step ends with the fast suites green, `--stdlib --strict` 0/0, `cargo clippy` with no new warnings and `gardelc fmt --check` clean on changed `.gdl` files; the full suite runs once at the end, then Linux and ASan.

### Step 1: The plan, and §1.5
- [x] This plan, approved (2026-12-14).
- [x] `ffi_plan.md` §1.5 and G.8 rewritten for P1. The guide's section "Talking to a worker process" waits for Step 3, so that it shows `gport` as it is.

### Step 2: `gport`
- [x] `gport/` (depends on `gjson`): `LINES` (P3), `PORT` (P4–P6, P8), `PORT_REPLY`, `PORT_ERROR`; verifies 0/0 under `--strict` (110 s with an empty cache, `gjson` included). `README.md`.
  - **Shape.** Gardel refuses a cycle between modules of different files (E0103), and `group` verification is not built, so a step result never holds the module that makes it: `LINES.feed` gives `Fed(lines, rest) | Overlong` (`LINES_STEP`) and `LINES.continued(rest)` makes the next `LINES`; `PORT` is the state with small transitions (`started`, `holding`, `ending`, `breaking`, ...), and the operations are in `PORTS` (`run`, `ask`, `output`, `exited`), whose results `PORT_ASK` and `PORT_OUTPUT` hold a `PORT`.
  - **Proofs.** `LINES.cut` collects lines with an accumulator (a self tail call, so a loop in C), newest first, and `LINE_TEXT.joined` is defined over that order, so the law needs no induction lemma; `LINE_TEXT.split_at` (with `LIST_OPS.take_drop`, `drop_step`) and `at_take` (by a fact routine) carry it. "At most once" is `PORTS.answered`'s `require waits`, so every path that answers is checked to answer a waiting id, which then leaves the table.
  - **Beyond P4–P8.** `PORT.limited(n)` sets the line limit (the test uses 64 bytes, since a script cannot carry 1 MiB). `ask` gives `Unsendable(Closed)` on a port with no worker or a broken one and `Busy` when 64 wait or the next id still waits (after a wrap), so it has no precondition. `gjson` writes object keys sorted, so a request is `{"body":...,"id":n}`.
- [x] `tests/gport.rs` (P9, first half), 4 tests, 163 s: `gport` under `--strict`; a client proves 7 claims through the contracts (the lines rejoin, plain lines, an asked id waits, an answered one does not, a broken port sends nothing, output adds no request, an exit leaves none), and 4 claims past them fail; `gport/tests` (`PORT_CHECK`) from scripts: replies split across chunks and out of order, `\r\n`, an `error` reply, a line not JSON, an unknown id, a line past 64 bytes, an exit while requests wait, a failed start, and the request lines on standard error. Clippy clean.

### Step 3: `examples/port_echo`
- [x] The program and `worker.py` (P7); verifies 0/0 under `--strict` (3 min with an empty cache, `gport` and `gjson` included); `README.md`.
  - **State.** `ECHO_STATE`: the `PORT`, a `LINES` of 4 KiB for the worker's standard error (it comes in pieces of any size, so each whole line is logged once, and what is left at the exit), and three flags: a line is being read, the input has ended, the worker has answered. A line is read only when the port has room, so 64 waiting requests pause the input rather than give `Busy`.
  - **Found and fixed in the host.** A `RunProcess` that fails to start posts its `ProcessFailed` from the loop itself, with no helper thread, and did not set `gardel_loop_answered`, so `gardel_take_answer` never read it: a program whose only command was that `RunProcess` (`port_echo nosuch`) hung. `files_procs` did not see it, as its other commands start threads. `host_files.rs` sets the flag there, as `ReadClock` does; `port_echo.rs` checks it.
  - **Found and fixed in `tests/gport.rs`.** `gardelc` writes `build` under its working directory, so the scripted test ran a `port_check` binary left in `gport/tests/build` by a build by hand, not the one it had just built. It now runs the binary in its own temporary directory.
- [x] `tests/port_echo.rs` (P9, second half), one test, 124 s: `--strict` and the build; 100 lines through a live Python (more than 64, with an empty line and `ñandú`), recorded; the log replayed with the interpreter's name changed in its `arg` and its `RunProcess` to one that does not exist, same output; a missing worker file (exit 1, Python's "can't open file" as a warning, and the hint); a missing interpreter (exit 1, "cannot start the worker" and the hint). The guide: "Talking to a Worker Process" in §14, before "The State Proves Itself", with `port_echo` as its example. CHANGELOG. Clippy clean; `files_procs` 6/6 with the host fix.

### Step 4: Windows full suite, then Linux and ASan
- [x] The full suite on Windows, on `60b46ca`: 704 passed, 0 failed, in 222 min, the gtui timing test among them.
- [x] Linux in Docker (gcc 13.3, Python 3.12.3), on `60b46ca`. Under ASan, with the system allocator: `files_procs` 6/6, `gport` 4/4, `port_echo` 1/1 (the live Python, the replay, a missing worker and a missing interpreter), 14 programs instrumented, no report, 223 s. The full suite: `--stdlib` and the 19 examples 0/0 under `--strict`, `port_echo` among them; 704 passed, and only gtui's frame timing failed (18.0 ms against 16, under the suite's load); alone it passes at 11.7 ms.

---

## 4. Risks

- **Proof time.** `LINES`' law is over `BYTES` slices and a loop; `PORT`'s table of waiting ids is like `TODO_STATE`'s, which took several rounds. Long literals go in a `functions` module, as in `TODO_SQL`.
- **Python's buffering and newlines.** Without `-u` (or a `flush`), replies wait in Python's buffer and the program hangs; on Windows, text mode writes `\r\n`. P2 and P7 cover both; the live test would show either.
- **Python in CI.** The Windows and Linux runners have it; the Linux image does. If one does not, the live test fails with a message, not a skip, so the gap is seen.
