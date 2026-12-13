# Phase G.6b, part 2: SQLite for Reactive Programs, Detailed Plan

**Status:** Decisions E1 to E9 approved by the user (2026-12-13). Steps 1 and 2 done on Windows (2026-12-13).

**Scope.** The rest of G.6b in [`ffi_plan.md`](ffi_plan.md): the SQLite service, the Gardel package that speaks to it, `examples/todo_api` keeping its todos in SQLite, and the replay test. The core of G.6b (`Native`/`NativeReply`, `[native.services]`, helper threads, logging and replay) is done ([`native_commands_plan.md`](native_commands_plan.md), 2026-12-06/07), and so is G.6 (handles, `gsqlite`, `sqlite_notes`, [`sqlite_plan.md`](sqlite_plan.md), 2026-12-13).

**Acceptance** (from `ffi_plan.md`): `todo_api` verifies 0/0 under `--strict`, keeps its todos across a restart, and a recorded session replays exactly with no database. The proven invariants of `TODO_STORE` are unchanged.

---

## 1. What exists today

Read from the code on 2026-12-13:

| Area | Today | What this part adds |
| :--- | :--- | :--- |
| Native commands | `Native(tag, service, request: BYTES)` and `NativeReply(tag, res: RESULT[IO_ERROR, BYTES])`. A service is `int32_t sym(const uint8_t *, size_t, gardel_bytes *)`, declared in `[native.services]`, run on its own helper thread, requests in order. Host errors: unknown service 2, after `Stop` 125. Tested with C services only. | A service written in Rust. `gardel-ffi` already documents the service form (`guard`, `BytesOut`), but no test builds one. |
| `gsqlite` (G.6) | Rust crate `gsqlite_shim` (`rusqlite` bundled, `Db { conn, message }`, `from_json`/`to_json` for the tagged row format D7); Gardel `SQLITE` (effectful routines over a `DB` handle), `SQL` (`params`, `rows`, `text`), `SQL_VALUE`. | The service reuses the shim's code, and the Gardel side reuses `SQL` and `SQL_VALUE` as they are. |
| Rust build | One generated crate per build, depending on each shim crate by path. A crate that two packages both depend on is built once (Cargo merges path dependencies). | A second crate may depend on `gsqlite_shim` by path. |
| `grest` (F.8) | `REST_ROUTER.on_await`: a handler gets a tag and returns `REST_OUTCOME.waiting(s, tag, cmds, sweeps, late)`; the request waits (at most 32); every event that is not the server's own goes to `wake(s, e): REST_WAKE[S]`, which may answer by tag (`REST_WAKE.answering`). `api_gateway` uses this, keeping its calls by tag in its state (`GATEWAY_CALLS`, at most 32). | `todo_api` waits on `NativeReply` the same way. |
| `todo_api` | A `reactive program`; state `TODO_APP = Starting \| Serving(REST_SERVER[TODO_STORE])`; port from the argument or `TODO_API_PORT`. `TODO_STORE`: `MAP[NAT, TODO]` and `next`, invariant `next_fits`, `keyed`, `fresh`; routines `empty`, `add`, `replace`, `remove`, `find`, `all`. `tests/todo_api.rs`: store proofs, a claim past the invariant fails, CRUD over sockets, bad command line, logging. All in memory: a restart loses every todo. | State persisted in SQLite, loaded at start. |

---

## 2. Decisions (approved 2026-12-13)

| # | Question | Proposal |
| :--- | :--- | :--- |
| E1 | **Where the service lives** | A new package `gsqlite_service/` at the root, depending on `gsqlite` (for `SQL`, `SQL_VALUE`). Its crate `native/service` (`gsqlite_service_shim`) depends on `gsqlite_shim` by path and exports one symbol, `gsqlite_service`; its `Gardel.toml` declares `[native.services] sqlite = "gsqlite_service"`. `gsqlite` itself declares no service, so `sqlite_notes`' trust report stays exactly as now, and a `program` does not get a service it cannot use. `gsqlite_shim` makes its JSON and error code public (`pub fn`) for the service crate. *Alternative:* the service in `gsqlite` itself: one package less, but every client of `gsqlite` gets a service entry and its trust-report line. |
| E2 | **The request format** | JSON, one object per request, with `op`: `{"op":"open","path":"todos.db"}` → `{"db":1}`; `{"op":"exec","db":1,"sql":"...","params":[...]}` → `{"changed":n}`; `{"op":"query",...}` → the rows of D7 (`[[{"i":"1"},{"t":"x"}],...]`); `{"op":"batch","db":1,"steps":[{"sql":...,"params":[...]},...]}` runs every step in one transaction (all or none) → `{"changed":[n,...]}`; `{"op":"close","db":1}` → `{}`. Parameters are the tagged values of D7, so `SQL.params`' output is spliced in. `batch` is new: a created todo and the next id must be written together (E5). |
| E3 | **Databases by number** | As §1.6 says: the service keeps its open connections in a table (a `Mutex<HashMap<u64, Db>>`, used only on its one helper thread), and gives out 1, 2, 3...; numbers are not reused. An unknown number is 21 (`SQLITE_MISUSE`); after `close`, 71 (`CLOSED`, as for G.6's handle). Connections still open at exit are dropped by the process ending (no release registry: nothing crosses as a handle). |
| E4 | **Errors** | A failure is a non-zero status, so `NativeReply(tag, Error(OsError(code)))` (§1.6): SQLite's primary code (`extended & 0xff`, as G.6), 21 for a request not in the format, 14 for an open that fails, 71 for a closed database. The message is lost; the service does not log. *Alternative:* status 0 with `{"error":c,"message":"..."}`, so the text reaches the program's log; it means two error paths in the gateway. |
| E5 | **Who owns the state** | `TODO_STORE` stays the state the server proves things of, in memory, with its invariant unchanged; SQLite is where it is kept. A write is sent when a request changes the store, and the request is answered only when the write has committed (the `on_await` route of `ffi_plan.md`), so a `201` means the todo is on disk. The store changes at once, in the handler (as now), so a request that follows sees it. Two tables: `todos(id integer primary key, title text not null, done integer not null)` and `meta(next integer not null)`, one row; a create writes both in one `batch`, so a deleted id is never given again after a restart either. |
| E6 | **A write that fails** | Memory and disk now differ, so the service stops: the failed request is answered `500`, and the server stops with exit status 1 at the next step, with a log line naming the code. On restart the store is loaded from the disk, which the clients that got `500` agree with. Requests already answered stay answered; writes queued behind the failed one are dropped by `Stop` and their requests closed unanswered. A write still unanswered after its sweeps (E8) is answered `503` and stops the server the same way, since its outcome is unknown. *Alternative:* change the store only when the write commits. It keeps the server running after a failure, but each waiting write must reserve its id and later requests must see pending changes; more state, more proofs. |
| E7 | **Loading at start** | `TODO_APP` gains `Opening`, `Loading` states before `Serving`. After the port: `Native(open)`, then a `batch` that creates the two tables if missing (and the `meta` row), then two queries, todos and `next`. `TODO_STORE` gains two routines, no new invariant clause: `starting_at(n)` (empty, `next = n`, requires `1 <= n <= 1000001`) and `restored(t)` (requires `t.todo_id < next` and `find(t.todo_id).is_none`, keeps `next`). Rows that break either requirement, or are not in the format, stop the program with exit status 1 and a message, before it listens. The database path is the second argument, else `TODO_API_DB`, else `todos.db`. |
| E8 | **Tags and limits** | The write's `Native` command uses the tag the server gave the request, so `wake` answers `NativeReply(t, ...)` with `REST_WAKE.answering(..., t, ...)`. The app state keeps the response to give per waiting tag (as `GATEWAY_CALLS` keeps its calls), at most 32. Start-up commands use tags 1, 2, 3 before the server exists. Each write may wait 10 sweeps (about 10 seconds). Reads (`GET`) are answered from memory at once, as now. |
| E9 | **The Gardel side of the service** | In `gsqlite_service`: `SQLITE_SERVICE` builds the request `BYTES` (`open`, `exec`, `query`, `batch`, `close`), and the command (`Native(tag, "sqlite", req)`); `SQLITE_REPLY` decodes a reply: `opened(res): RESULT[IO_ERROR, NAT]`, `changed`, `rows` (with `SQL.rows`). All are pure functions; the reply is untrusted input that enters through these `RESULT` gateways (§1.6). |

---

## 3. Steps

Each step ends with the fast suites green, `--stdlib --strict` 0/0, `cargo clippy` with no new warnings and `gardelc fmt --check` clean on changed `.gdl` files; the full suite runs once at the end, then Linux and ASan.

### Step 1: A service in Rust, and the plan's spec notes
- [x] First check: a Rust service declared in `[native.services]` and called by a reactive program. Already covered: `tests/rust_shims.rs`, `a_rust_native_service_answers` (G.4/G.5), which passed on Windows and under ASan on Linux on 2026-12-13 (`sqlite_plan.md`, Step 4). §1's "no test builds one" was wrong. It uses raw `extern "C"`; `gardel-ffi`'s `guard`, `BytesIn` and `BytesOut` cover the signature, so no change to `gardelc` or `gardel-ffi` is needed.
- [x] Spec §11.6 and the guide's list of commands: a service may be defined in a C file or a Rust crate, written with `guard` and `BytesOut`. No language change. The guide's SQLite example for reactive programs waits for Step 3, when `todo_api` shows it.

### Step 2: `gsqlite_service`
- [x] `gsqlite_shim` exposes what the service needs: `from_json`, `to_json`, `code` (a `rusqlite` error's primary code), `query_rows`, the three status constants, and re-exports `rusqlite` and `serde_json`, so both crates use one version of each. `gsqlite_query` uses `query_rows`. G.6's tests still pass; clippy (pedantic) clean.
- [x] `gsqlite_service/native/service` (`gsqlite_service_shim`): the `gsqlite_service` symbol, the request format (E2), the table of databases (a `Mutex<Vec<Option<Connection>>>`, E3), the errors (E4). Request handling is a pure `answer(&[u8]) -> Result<Json, Status>`; the test build defines `gardel_ffi_bytes_new` so it links. 4 Rust unit tests over `:memory:`: each `op`, with an integer, a real, a text with a quote, a blob, a null and non-ASCII text round-tripping (G.6 left real, blob and null untested); a `batch` that fails in its second step leaves nothing written (19); unknown (21) and closed (71) databases, `close` twice; requests out of format (21), a syntax error (1), an open that fails (14). Clippy (pedantic) clean.
- [x] `gsqlite_service/src`: `SQLITE_SERVICE`, `SQLITE_REPLY` (E9) and `SQL_STEP`, each in its own file; verifies 0/0 under `--strict` (27 s). `SQL` (in `gsqlite`) gains `params_json`, the parameters as JSON text, so a request can hold them; `params` is now `params_json(ps).to_utf8`. `README.md`.
- [x] `tests/sqlite_service.rs` (2 tests): `gsqlite_service` under `--strict`; and `gsqlite_service/tests` (`SERVICE_CHECK`, built in place, 1 min 38 s cold) sends every request once: a live run, recorded; a second run finds the first run's rows on disk; the recorded session replays with the database deleted and makes none; a script (`GARDEL_EVENTS`) gives the same output and opens nothing, with each request traced on standard error; the trust report. 68 s warm. Beyond the plan: the replay part of Step 4 is covered here for the service; `todo_api`'s own replay remains for Step 4.

### Step 3: `todo_api` on SQLite
- [ ] `TODO_STORE`: `starting_at` and `restored` (E7); the invariant clauses unchanged, and the existing store tests still pass.
- [ ] The app state (E5, E8): the store, and the responses waiting by tag; `create`, `update` and `delete` become `on_await` routes that send their write; `wake` answers on `NativeReply`, and stops on a failure (E6).
- [ ] Start-up (E7): `Opening`, `Loading`, then `Serving`; the database path.
- [ ] `todo_api` verifies 0/0 under `--strict`. If its proof time grows past a few minutes, stop and record it here before going on.
- [ ] README: the database, the start-up, what a `500` means.

### Step 4: Tests
- [ ] `tests/todo_api.rs`: CRUD over sockets as now (with a database in a temp dir); the todos and the next id survive a restart (a deleted id is not given again); a database that is not one (26) stops it before it listens.
- [ ] A recorded session replays exactly with the database file deleted (the item left open in `ffi_plan.md`).
- [ ] A write failure stops the server with exit status 1 after answering `500`: a script (`GARDEL_EVENTS`) gives `NativeFailed` for a write.
- [ ] Trust report of `todo_api`: the `sqlite` service and its symbol, the two crates, and `gsqlite`'s five `SQLITE` routines and `DB` handle, which are linked in with `gsqlite_shim` though `todo_api` calls none (seen in Step 2's check program; the plan first said "no foreign routine").

### Step 5: Windows full suite, then Linux and ASan
- [ ] The full suite on Windows.
- [ ] Linux in Docker: `sqlite_service`, `todo_api`, `native_commands` under ASan with `GARDEL_RUST_PROFILE=dev` and SQLite instrumented (as in G.6), then the full suite.

---

## 4. Risks

- **Proofs of `todo_api`.** The state grows a table of waiting responses, and the handlers change shape (`waiting` outcomes). `api_gateway` did the same and verifies, but its proofs were slow to get right. E6's alternative would cost more here.
- **A Rust service is untested.** Step 1 checks it first, so a gap in the build shows before the rest is written.
- **Build time.** `todo_api` and `gsqlite_service`'s test now build SQLite too: two more cold builds of about 2 minutes each on each platform (D10 of `sqlite_plan.md` limited it to one). A shared Cargo target directory for tests is the remedy if it hurts.
- **A lost write after a late answer.** With E6, a write answered `503` after its sweeps may still commit later; the server has stopped by then, and the restart loads what was committed. The client was told the outcome is unknown, which is true.
- **`gtoml` parity.** `tests/gtoml.rs` skips manifests with `[native.services]`; `gsqlite_service` and `todo_api` join that list.
