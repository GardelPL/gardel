# Phase G.6b: Native Commands, Detailed Plan

**Status:** Implemented and verified on Windows (2026-12-06), and on Linux with ASan clean (2026-12-07, §3, Step 6).

**Scope.** This plan covers the core of G.6b from [`ffi_plan.md`](ffi_plan.md) (§1.6, G-D7): `COMMAND.Native` and `EVENT.NativeReply` in the prelude, `[native.services]` in `Gardel.toml`, the reactive host's per-service helper threads with logging and replay, native services in `gardelc --trust-report` and `gardelc doc` (closing G.7's remaining item), and a C echo/sleeper test suite on Windows, Linux, and AddressSanitizer.

**Deferred to after G.4–G.6.** The SQLite service (`gsqlite_service`), `gsqlite_reactive`, and wiring `examples/todo_api` to SQLite remain in [`ffi_plan.md`](ffi_plan.md) G.6b and wait on Rust shims (G.4, G.5) and SQLite (G.6).

---

## 1. What exists today

Read from the code on 2026-12-05:

| Area | Today | What G.6b touches |
| :--- | :--- | :--- |
| Prelude | `stdlib/core/command.gdl` (24 variants, ends with `ConnectWithin`), `stdlib/core/event.gdl` (25 variants, ends with `EnvRead`). A repo-wide search finds zero occurrences of `Native` or `NativeReply` in `.gdl` files (no `E0112` constructor clashes). | Append `Native(tag: NAT, service: STRING, request: BYTES)` to `COMMAND` and `NativeReply(tag: NAT, res: RESULT[IO_ERROR, BYTES])` to `EVENT`. |
| Manifest | `manifest.rs`: `NativeSection { c, link }`; `parse_table_header` accepts single-segment `[table]` names only (`project`, `dependencies`, `native`); `parse_value` already supports inline tables `{ k = "v" }`. `tests/gtoml.rs` checks `gtoml` parity on every manifest in the repo (skipping manifests with arrays in `[native]`). | Declare services mapping `service_name -> c_symbol`, validate both, carry them on `Package.manifest.native` (dependencies included), and reject duplicate service names across packages. |
| Reactive host | `c11_typed.rs`: `REACTIVE_RUNTIME` (`gardel_host_kind`, `gardel_host_event`, `gardel_log_event`, `gardel_next_scripted_event`, `host_command_code`, `host_command_log`, `host_event_code`). `GARDEL_NET_EXIT_MS = 1000` for `Stop` draining. `host_files.rs` implements F.11a/H.1 helper threads (`gardel_answer_taken`, `gardel_log_host_event`, `gardel_script_host`, `gardel_file_value` returning `RESULT[IO_ERROR, BYTES]`, `gardel_stop_procs`). | Add `GARDEL_HOST_NATIVE_REPLY`, per-service worker thread + FIFO queue, `gardel_host_native`, log/script encoding & parsing, and `Stop` drain (≤ 1 s). Reuse `gardel_file_value` for `RESULT[IO_ERROR, BYTES]`. |
| FFI header & allocator | `c11_typed.rs`: `gardel_ffi_bytes_new` and `build/gardel_ffi.h` prototypes are emitted only when `self.has_foreign` is true. `main.rs`: `gardel_alloc`/`gardel_free` use per-thread TLS magazines (`TlsAlloc` on Windows, `_Thread_local` on Linux) backed by the shared `gardel_depot`, so a long-lived helper thread can allocate via `gardel_ffi_bytes_new` and the main thread can free without unbounded hoarding. | Emit `gardel_ffi_bytes_new` and `build/gardel_ffi.h` whenever the build has foreign routines **or** native services, including `extern int32_t <sym>(const uint8_t *, size_t, gardel_bytes *);` for each declared service so `-include build/gardel_ffi.h` checks signatures at `gcc` time. |
| Trust report & docs | `trust_report.rs`: `PackageTrust { name, version, c_files, link, routines }`, rendered in text, `--json-diagnostics`, and `gardelc doc` ("Trusted code"). | Add `services: Vec<(String, String)>` (service name, C symbol) to `PackageTrust`, text/JSON reports, and `gardelc doc`. |
| `gtrace` | `gtrace/src/log_entry.gdl` parses log lines generically into `LogEvent(name, fields)` and `LogCommand(name, fields)` split on `:`. | Works automatically as long as service names cannot contain `:`. |
| `VERIFIER_SOURCES` | `main.rs` ~18343 lists compiler `.rs` files in sorted order. | If a new `host_native.rs` is added, insert it in sorted order (between `host_files.rs` and `main.rs`). |

---

## 2. Decisions (settled 2026-12-06)

| # | Question | Decision |
| :--- | :--- | :--- |
| S1 | **Manifest syntax for services** | **`[native.services]`** as in G-D7 (`ffi_plan.md`): `parse_table_header` in `manifest.rs` accepts `[native.services]` with `service_name = "c_symbol"` string entries. `tests/gtoml.rs` skips manifests with `[native.services]` until `gtoml` supports dotted table headers, just as it already skips `[native]` arrays. |
| S2 | **Service names, C symbols, and collisions** | Service names must match `[A-Za-z_][A-Za-z0-9_-]*` (no `:`, whitespace, `%`, or control chars, so log/script parsing is unambiguous). C symbols are checked with `manifest::is_valid_c_symbol` (`E0508` rules). Duplicate service names across packages and duplicate C symbols mapped by two services (within a manifest or across packages) are rejected at manifest/package-load time so no C symbol runs on two helper threads at once. A service symbol that clashes with a `foreign "C"` routine symbol is `E0504`. |
| S3 | **Log and script forms** | Follow `ffi_plan.md` G.6b and `host_files.rs` (`FileRead`/`FileReadFailed`):<br>- **Event (log & `GARDEL_EVENTS`):** `NativeReply:<tag>:<text>` (status 0, percent-encoded `BYTES` via `gardel_log_text`/`gardel_script_text`) and `NativeFailed:<tag>:<code>` (non-zero status).<br>- **Command (log):** `Native:<tag>:<service>:<text>` (percent-encoded request `BYTES`).<br>- **Scripted stderr trace (`GARDEL_EVENTS`, not replay):** `native: <tag> <service> <text>`.<br>In scripted and replay modes, no service thread is started and no C service symbol is called. |
| S4 | **Status codes for host-generated errors** | When the host itself rejects a `Native` command (not the service):<br>- **Unknown service:** `NativeReply(tag, Error(OsError(2)))` (`ENOENT` on both Windows and Linux), delivered immediately on the answer queue (just like `ReadClock`).<br>- **Request sent while stopping / after `Stop`:** `NativeReply(tag, Error(OsError(125)))` (or drop if the event loop has already exited `step` — see S5). Using fixed positive integers (`2` for unknown service, `125` for cancelled/stopping) keeps logs and tests identical on Windows and Linux. |
| S5 | **Helper-thread lifecycle & `Stop` semantics** | One helper thread per declared service, spawned lazily on the first `Native` command for that service. Each service has a mutex, a condition variable (Win32 `CONDITION_VARIABLE` / POSIX `pthread_cond_t`), a FIFO linked list of `{ tag, req_buf, req_len }`, and a `stopping` flag. Request bytes are copied to a `malloc`'d buffer before queuing so the main thread can drop its `GardelBytes` immediately. On status `0`, the helper passes the `gardel_bytes` reply (allocated via `gardel_ffi_bytes_new`) to the event loop; on non-zero status, `reply` is ignored. On `Stop`: set `stopping = true`, discard unstarted queued requests, wake all started service threads, and wait at most `GARDEL_NET_EXIT_MS` (1000 ms) total for any in-flight call to finish (matching socket drain), then exit. Any `Native` command emitted alongside `Stop` (in `Stop`'s command list) is answered/rejected without starting new work. |
| S6 | **Zero-service programs stay unchanged** | A reactive program with no `[native.services]` (and no `foreign "C"` routines) emits no `gardel_ffi_bytes_new`, no service table, and no helper-thread code; an existing reactive program's `.c` gains only the `Native`/`NativeReply` switch arms needed by the prelude `COMMAND`/`EVENT` types. |

---

## 3. Steps

Each step ends with `cargo test` green (fast suites during edits, full suite at the end), `gardelc --stdlib --strict` 0/0, `cargo clippy --all-targets` with 0 errors and no new warnings, and `gardelc fmt --check` clean.

### Step 1: Specification & Guide
- [x] **Spec §11.6**: Add `Native(tag: NAT, service: STRING, request: BYTES)` to `COMMAND` and `NativeReply(tag: NAT, res: RESULT[IO_ERROR, BYTES])` to `EVENT`; document the rules from `ffi_plan.md` §1.6 (one helper thread per service, FIFO order, no blocking, untrusted `BYTES` reply, exact replay, host error codes, 1 s `Stop` drain) and the scripted/log forms (S3).
- [x] **Spec §11.7**: Cross-reference native services and update the trust-report description to include them.
- [x] **Guide**: Add a short subsection under "Calling C: Foreign Routines" showing a reactive program calling a C service via `Native`/`NativeReply` and `[native.services]`.

### Step 2: Prelude (`COMMAND` & `EVENT`)
- [x] Append `| Native(tag: NAT, service: STRING, request: BYTES)` to `stdlib/core/command.gdl`.
- [x] Append `| NativeReply(tag: NAT, res: RESULT[IO_ERROR, BYTES])` to `stdlib/core/event.gdl`.
- [x] Verify `--stdlib --strict` 0/0.

### Step 3: Manifest & Validation
- [x] `manifest.rs`: Add `services: Vec<(String, String, usize)>` to `NativeSection`, parse `[native.services]` (per S1), validate service names and C symbols (per S2), and check for cross-package service name collisions when assembling `NativeBuildInputs`.
- [x] `foreign.rs`: Check `E0504` symbol clashes between `foreign "C"` routines and declared native services.
- [x] Unit tests in `manifest.rs` for valid `[native.services]`, invalid service name (e.g. containing `:`), invalid/reserved C symbol, duplicate service name in one manifest, and duplicate service name across a dependency.
- [x] Update `tests/gtoml.rs` for `[native.services]`.

### Step 4: C Backend & Reactive Runtime
- [x] `c11_typed.rs`:
  - Emit `gardel_ffi_bytes_new` and `build/gardel_ffi.h` whenever `has_foreign || !native_services.is_empty()`.
  - Add `extern int32_t <sym>(const uint8_t *request, size_t len, gardel_bytes *reply);` prototypes to `build/gardel_ffi.h` and to the generated `.c` service table `static struct gardel_native_service gardel_native_services[] = { ... };`.
  - Add `GARDEL_HOST_NATIVE_REPLY` to `gardel_host_kind`.
  - Wire `host_command_code("Native")`, `host_command_log("Native")`, and `host_event_code("NativeReply")` (reusing `gardel_file_value(ev)`).
  - Pass `native_services` from `NativeBuildInputs` in `main.rs`.
- [x] `host_native.rs` (new module, added to `VERIFIER_SOURCES` in sorted order) and `host_files.rs`:
  - Per-service worker state, lazy thread spawn (`gardel_thread_run`), FIFO queue, mutex + condvar (`SRWLOCK`/`CONDITION_VARIABLE` on Windows, `pthread_mutex_t`/`pthread_cond_t` on POSIX).
  - `gardel_host_native(uint64_t tag, GardelString service, GardelBytes req)` with scripted/replay, unknown-service (`2`), stopping (`125`), and live FIFO dispatch.
  - Worker thread loop calling `fn(req, len, &reply)`, posting `GARDEL_HOST_NATIVE_REPLY` with `gardel_bytes` or `OsError(status)`.
  - `gardel_native_finish(void)` called during `Stop` (bounded to 1000 ms).
  - Log & script hooks: `NativeReply:<tag>:<text>`, `NativeFailed:<tag>:<code>`.

### Step 5: Trust Report & `gardelc doc`
- [x] `trust_report.rs`: Add `services` to `PackageTrust`, include them in `is_empty()`, text output, `--json-diagnostics` output, and totals line.
- [x] `doc_cmd.rs` (via `trust_report::markdown`): List native services in the "Trusted code" section on the package front page.
- [x] Update `tests/trust.rs` with a fixture declaring `[native.services]` (including via a dependency).

### Step 6: Tests (Windows, Linux, ASan)
New integration suite `gardelc/tests/native_commands.rs` using C shims only (`gcc` alone):
- [x] **Echo service (live):** Reactive program sends `Native(1, "echo", ...)` through `Native(3, "echo", BYTES.empty)`, receives exact replies in FIFO order, stops with exit 0; verifies under `--strict`.
- [x] **Non-blocking concurrency:** A `sleeper` C service sleeps 500 ms while a timer ticks every 50 ms; ticks arrive on time before the reply.
- [x] **FIFO ordering per service:** Stateful counter in C echo service increments 1, 2, 3 across back-to-back requests with no locks.
- [x] **Cross-thread allocation & free:** Echo service allocates 200 replies (64 B and 4096 B) via `gardel_ffi_bytes_new` on the helper thread; main thread consumes and drops them cleanly.
- [x] **Error paths:**
  - Unknown service name → `NativeReply(tag, Error(OsError(2)))` immediately.
  - Service returning non-zero status (`5`) → `NativeReply(tag, Error(OsError(5)))` and out `reply` is ignored.
  - Request sent in `Stop.cmds` never invokes the service; `Stop` finishes within ~1 s even with a 5 s in-flight service.
  - Signature mismatch in C service shim → `E0401` from `-include build/gardel_ffi.h`; symbol clash with `foreign "C"` → `E0504`.
- [x] **Scripted run, recording, and replay:**
  - Run under `GARDEL_EVENTS` and `GARDEL_REPLAY` against an `abort()`-ing C shim: prints `native: ...` on stderr and never calls the C service; recorded log contains `command Native:...` and `event NativeReply:...`.
- [x] **Dependency service:** Dependency declaring `[native.services]` links into its reactive client.
- [x] **Linux & ASan:** Run `native_commands` and `trust` on Linux with `-fsanitize=address -fno-omit-frame-pointer -g -DGARDEL_SYSTEM_ALLOC` and record the result here, then run the full test suite.
  - Result (2026-12-07, the working tree on top of 82bc7c4, Ubuntu 24.04 in Docker, gcc 13.3, z3 4.12.1). ASan: `native_commands` 7/7, `trust` 6/6, `ffi` 39/39 and `gmath` 4/4 with a `gcc` wrapper first on `PATH` that adds the flags above, and `ASAN_OPTIONS=detect_leaks=0:halt_on_error=1:exitcode=99:log_path=...`, so a report from a program whose output a test captures is still kept; 27 programs built instrumented, 25 of them with native services, 0 ASan reports. That covers the exit after `Stop` with a service thread still inside a 5 s C call.
  - Full run (`inside.sh`, after `cargo clean -p gardelc`): the stdlib and the 17 examples verify 0/0 under `--strict`; the 258 unit tests and every suite pass but `gtui`'s `a_full_redraw_of_200_by_60_fits_a_frame`, which also failed alone (19.6 ms a frame against 16 ms). Not a regression: run twice each, back to back, on 1bb4a7c (before G.6b) and on G.6b, it took 20.1 and 18.4 ms against 22.4 and 17.9 ms. The Docker VM was slower that day than on 2026-12-05 (12.5 ms alone).

---

## 4. Costs and Risks

- **Cold proof cache.** Editing `stdlib/core/command.gdl`, `stdlib/core/event.gdl`, and `.rs` files invalidates every proof cache once. As in G.1–G.3, land all Rust/stdlib changes before running the long server suites (`grest`, `api_gateway`, `todo_api`, `hello_api`).
- **Concurrency & memory bugs.** The helper-thread queue, event-loop wakeup, and `Stop` drain (especially a helper thread still running a C call when the 1 s timeout expires) are the sharpest edges. On timeout, `Stop` must **not** free a service's queue/mutex while the thread is still inside the C call — the process is about to `_Exit`, so leaving the stuck thread's state intact avoids use-after-free races.
- **Allocator on non-OpenMP threads.** `gardel_alloc` lazily initializes TLS per thread and returns full magazines to `gardel_depot`, which fits one long-lived thread per service. Still, verify both normal allocator and `-DGARDEL_SYSTEM_ALLOC` + ASan on Linux.
- **Cross-platform error codes.** Choosing fixed host error codes (S4) avoids Windows vs Linux log divergence on unknown-service and post-`Stop` errors.

---

## 5. Settled decisions & review fixes

Confirmed 2026-12-06 (S1–S6 all settled):
1. **S1:** `[native.services]` table header in `Gardel.toml` (matching G-D7; `tests/gtoml.rs` skips it until `gtoml` gains dotted headers).
2. **S2:** Service names `[A-Za-z_][A-Za-z0-9_-]*`; C symbols validated by `E0508` rules; duplicate service names and duplicate C symbols across services rejected (both within one manifest and across packages); clashes with `foreign "C"` routines rejected as `E0504`.
3. **S3:** `Native:<tag>:<service>:<text>` (log), `native: <tag> <service> <text>` (scripted stderr), `NativeReply:<tag>:<text>` and `NativeFailed:<tag>:<code>` (events).
4. **S4:** Fixed cross-platform `OsError` codes `2` (unknown service) and `125` (stopping/cancelled); spec §11.6 notes that services should avoid returning `2` or `125` if callers distinguish host vs service errors, and must not allocate with `gardel_ffi_bytes_new` on non-zero status.
5. **S5–S6:** One lazily started helper thread per service with FIFO queue and 1 s `Stop` drain; zero-service programs emit no `gardel_ffi_bytes_new` or service-thread code.

**Corrections after G.6b's review (2026-12-06):**
- Rejected two services mapping to the same C symbol (within one manifest and across packages) in `manifest.rs` so no C symbol can run on two helper threads concurrently.
- Added line numbers (`Gardel.toml:<line>` / `"line": <n>`) for native services in `trust_report.rs` and `gardelc doc`.
- Documented host error code collision (`2`/`125`) and no-allocation-on-error rule in spec §11.6 and `guide/GUIDE.md`.
- Tightened `Stop` drain test bound in `tests/native_commands.rs` to `>= 0.9 s` and `< 2.2 s`.
- Updated `ffi_plan.md` status and checkboxes.
