# Phase G.6: Foreign Handles and SQLite, Detailed Plan

**Status:** Decisions D1 to D10 approved by the user (2026-12-12). Step 1 (spec and guide) done; Step 2 (handles in the compiler) and Step 3 (`gsqlite`, `sqlite_notes`) done on Windows (2026-12-13). The toolchain check of §1 is done.

**Scope.** G.6 of [`ffi_plan.md`](ffi_plan.md): opaque foreign handle types, their release by the runtime, an explicit `close`, the `gsqlite` package over `rusqlite`, and `examples/sqlite_notes`. G.6b's SQLite service, the reactive wrapper and `todo_api` come after, and reuse the shim and the row format chosen here (D7).

---

## 1. What exists today

Read from the code on 2026-12-12:

| Area | Today | What G.6 touches |
| :--- | :--- | :--- |
| Opaque types | `representation {NONE}` hides a module's fields: `CONN_ID` is a record `{ id: U64 }` that only the runtime builds (`make_CONN_ID`), so a program can store and compare one but never forge it. | A handle is opaque the same way, but its value is a foreign pointer, and the runtime must release it. |
| Memory | Reference counts (`_Atomic uint64_t _rc`, `dup_*`, `drop_*` in `c11_typed.rs`). Task C.4: **no release at program exit**, so a value still alive when `main` returns is never dropped. | Dropping the last reference to a handle calls its release symbol. Because of C.4, the handles still alive at exit need a registry, released from `atexit`. |
| Crossing types | `foreign.rs`: `is_crossable_param_type`, `is_crossable_result_type`, `E0501` to `E0508`. `ffi_plan.md` G-D4 already reserves a row: "opaque handle (G.6): `void *`, freed by a declared release symbol". | A handle crosses as `void *`, both ways, and only in effectful routines (D4). |
| Errors | `IO_ERROR` = `EndOfInput \| Decode(cause) \| OsError(code: I64)`. A shim status `s ≠ 0` becomes `Error(OsError(s))`. `gardel-ffi`: `OK = 0`, `PANICKED = 70`. | "Closed" is a status code, not a new `IO_ERROR` variant: the name `Closed` is already an `EVENT` constructor (D6). |
| Exit 70 | A failed foreign `ensure` calls `exit(70)` (`c11_typed.rs`), which runs `atexit` handlers. | The handle registry must not run shim code after a contract violation (D3). |
| Rust build | G.4/G.5 (44d3aa0): one generated crate per build, always `--release`, `CARGO_TARGET_DIR=build/rust/target` per project. | A debug build for the ASan run (D9). |
| Spec | §11.7 requirement 7: "Handles have an explicit lifetime. Opaque foreign resources (planned in Phase G.6) carry an explicit close and release symbol." | Becomes a subsection, "Handles". |

**Checked by hand (2026-12-12, `scratchpad/sqliteprobe`):** `rusqlite` 0.32 with `features = ["bundled"]` builds as a `staticlib` for `x86_64-pc-windows-gnu`; the `cc` crate compiles SQLite's C with the MinGW toolchain without any setting. Linked by MinGW `gcc` 13.2 with the usual five system libraries (`kernel32 ntdll userenv ws2_32 dbghelp`, no new ones), an in-memory database sums `40 + 2` and prints `42`. The executable imports only UCRT and system DLLs, no `msvcrt.dll`. Cold build: 1 min 50 s (SQLite's C is most of it); the archive is 20 MB. Linux is not checked yet, but `rusqlite` bundled is routine there.

---

## 2. Decisions (approved 2026-12-12)

| # | Question | Proposed decision |
| :--- | :--- | :--- |
| D1 | **Syntax** | A handle is a module whose representation is a foreign pointer: <br>`module DB` <br>`representation {NONE}` <br>`  foreign handle "gsqlite_release"` <br>`end` <br>The module may have no fields and no `satisfies`; it may have features written in Gardel over its foreign routines (none needed for SQLite). *Alternative:* the one-line `foreign handle DB release "gsqlite_close"` sketched in `ffi_plan.md`, a new kind of top-level declaration. The module form reuses `representation {NONE}`, keeps "a type is a module", and gives the type a place for documentation and `gardelc doc`. |
| D2 | **What a handle is at run time** | A reference-counted box, like every other value: `{ _rc, void *ptr, release }`. Copying a handle copies the reference; the release symbol is called once, when the last reference goes. The shim sees only `ptr`. A shim that returns `NULL` where a handle is due (status 0, or a plain `IO[DB]`) is a shim bug: the program stops with `error: foreign contract violated: <MODULE>.<routine>.handle` and exit 70, under the implicit label `handle`, as a `CHAR` out of range does under `range`. |
| D3 | **Release at exit** | Live handles are kept in a registry (a doubly linked list under a mutex, since a drop can happen on an OpenMP worker). An `atexit` handler releases those still alive, newest first, when the program ends normally (`main` returns, `IO.exit`, a reactive `Stop`). After exit 70 they are *not* released: a shim has just broken its contract, and running more of its code is worse than leaving a file to the OS (SQLite recovers its journal on the next open). |
| D4 | **Where handles may appear** | A handle type may appear in the parameters and results of **effectful** foreign routines only (`IO[DB]`, `IO[RESULT[IO_ERROR, DB]]`, parameters of `IO` routines). A pure foreign routine with a handle parameter or result is error `E0509 foreign_handle_in_pure`: reading through a handle is never deterministic. Gardel code may store handles in records, lists and locals and pass them around. So a handle cannot be compared (`=` or `equals`, D1: no `satisfies`), cannot be built by Gardel code, and cannot reach a `reactive program` (it calls no effectful routine, and no event carries one), which keeps logs and replays unchanged. |
| D5 | **Bad declarations** | `E0510 foreign_handle_invalid`: a `foreign handle` with fields, with `satisfies`, with a symbol that is not a C identifier, or outside `representation {NONE}`. The release symbol joins the symbol-clash check (`E0504`), `gardel_ffi.h` gets its prototype `void sym(void *);` (so `gcc` checks a C shim, `E0401`), and `ffi-bindings` writes `const _: unsafe extern "C" fn(*mut c_void) = crate::sym;` for a Rust one. The trust report lists each handle type with its release symbol. |
| D6 | **`close` and use after close** | `close(db): IO[UNIT]` is an ordinary effectful routine of the library, idempotent. The shim keeps a closed flag, so a call through a closed handle returns status `CLOSED` = 71 (`Error(OsError(71))`), never undefined behaviour, and release after close frees only the shim's wrapper. `gardel-ffi` gains `Handle<T>`, so the safe way is the easy way, as `BytesOut` is for buffers: `Handle::new(T) -> *mut c_void`, `Handle::with(ptr, |t| ...)` (gives `CLOSED` when closed), `Handle::close(ptr)`, `Handle::release(ptr)`. *Not done:* a type-level check that a handle is not used after `close` (typestate). It would need linear types, which Gardel has only for `IO` values. |
| D7 | **Rows and parameters** | They cross as `BYTES` holding JSON, decoded in Gardel with `gjson` through a gateway that returns `RESULT`. One row format serves G.6 and G.6b, whose service protocol `ffi_plan.md` already fixes as JSON. A value is tagged, so no type is guessed: `null`, `{"i": "42"}`, `{"t": "text"}`, `{"b": "68656c"}` (hex), `{"r": "1.5"}` (decimal text). Integers and reals travel as text, so no precision is lost in JSON numbers. Gardel side: `SQL_VALUE = Null \| Int(I64) \| Real(STRING) \| Text(STRING) \| Blob(BYTES)`; a real stays decimal text, since Gardel has no `F64` parser yet. Parameters are always bound (`?1`, `?2`), never spliced into the SQL. |
| D8 | **The library** | A package `gsqlite/` at the root, like `gjson` and `gmath`: `[native] rust = ["native/sqlite"]` over `rusqlite` with `bundled` (no system library on either platform), depending on `gjson`. Module `SQLITE`: `open(path: STRING): IO[RESULT[IO_ERROR, DB]]`, `exec(db, sql: STRING, params: LIST[SQL_VALUE]): IO[RESULT[IO_ERROR, NAT]]` (rows changed), `query(db, sql, params): IO[RESULT[IO_ERROR, LIST[LIST[SQL_VALUE]]]]`, `close(db): IO[UNIT]`, and `message(db): IO[STRING]`, the text of the last error. Status codes: SQLite's primary result codes (1 to 28), `PANICKED` (70), `CLOSED` (71). `examples/sqlite_notes`: `add <text>`, `list`, `delete <id>` on `notes.db` (or `--db PATH`). |
| D9 | **Debug build, for ASan** | `GARDEL_RUST_PROFILE=dev` makes `gardelc` build the shims with Cargo's `dev` profile (overflow checks, debug assertions), into the same target directory. The ASan run sets it, and passes `-fsanitize=address` to SQLite's C through `cc`'s `CFLAGS`, so SQLite's own memory use is instrumented as well as Gardel's runtime. Rust code itself stays uninstrumented (that needs a nightly compiler), as in G.4. |
| D10 | **Test cost** | A cold build compiles SQLite (about 2 minutes), and each project has its own `build/rust/target`. So the tests that need SQLite build `examples/sqlite_notes` in place (its `build/` is ignored by git) and copy nothing; the handle machinery itself is tested with small C shims, which need only `gcc`. Tests that need Cargo skip with a message when it is absent, as in G.4. |

---

## 3. Steps

### Step 1: Spec and guide
- [x] §11.7: requirement 7 becomes a "Handles" subsection (D1 to D6): syntax, the box and the single release, release at exit and not after exit 70, effectful-only (`E0509`), `E0510`, `close` and `CLOSED`. G-D4's handle row filled in; `E0509` and `E0510` added to the diagnostics; the trust report gives handle types.
- [x] The guide: "A Handle" after "A Shim in Rust", with `DB` and `Handle<T>`. Also in the spec: shim obligation 6, the handle row of the crossable-types table, the release prototype in `gardel_ffi.h`, `handle` beside `range` in §11.8's exit 70, and `GARDEL_RUST_PROFILE=dev` in the Rust subsection.
- [x] `ffi_plan.md`: G-D6 still says `panic = "abort"`; R3 replaced it. Status line, and the G.4/G.5 boxes, which are done.

### Step 2: Handles in the compiler, tested with C shims
- [x] Parser: `foreign handle "sym"` in `representation {NONE}`. `ModuleDecl` gains `foreign_handle`, and the representation is an empty record; a field after the clause is a parse error naming `E0510`. `gardelc fmt` keeps the clause as written.
- [x] Checks: `E0509`, `E0510`, `E0504` for release symbols; handle types are crossable in effectful routines. `foreign.rs`: `handle_types` gives the build's handles, and the crossing checks take them. Two handles may share a release symbol (same signature); a routine may not use one.
- [x] Verifier: a handle type is an uninterpreted type with no fields and no equality. Its representation is hidden even in its own module, so no two handles are provably equal; comparing two in code is refused.
- [x] C backend: the box, `dup`/`drop` calling release on the last drop, the registry and its `atexit` handler, the null check, `void *` across the call (argument and both result forms), the `gardel_ffi.h` prototype. The registry (`GARDEL_HANDLE_RUNTIME` in `c11_typed.rs`) is emitted only into programs that use a handle; its lock is a spin flag, as the allocator's depot uses; the `atexit` handler is installed by the first handle. `gardel_ffi_violation` sets the flag that stops any release after exit 70. Exit 1 (out of memory) still releases, through `atexit`: release frees memory and the runtime has nothing else to protect.
- [x] `gardel-ffi`: `Handle<T>`, `CLOSED`; `ffi-bindings` for release symbols. Trust report. `Handle<T: Send>` keeps the value in a `Mutex<Option<T>>`: `with` gives `CLOSED` once it is `None`, `close` takes it, `release` frees the box. The bindings of a module check the release symbol of every handle its routines take or give, and handles cross as `*mut c_void`. The trust report lists `handle M  release "sym"  file:line` (JSON `handles`, and `gardelc doc`), and counts handle types only where there are some. `GARDEL_RUST_PROFILE=dev` (D9) is implemented here too, as the spec already gives it.
- [x] Tests (C shims, `gcc` only): a counter handle whose release logs to stderr: released once when the last copy goes, once at exit for one still alive, not at all after exit 70; use after close gives `Error(OsError(71))`; a null handle stops with exit 70; `E0509`, `E0510`, `E0504`. A Rust `Handle<T>` test in `rust_shims.rs`. `tests/handles.rs` (4 tests; also `E0508` for a reserved release symbol, `==` refused, both null forms, the header's prototypes and the trust report); `rust_shims.rs`: `a_rust_handle_closes_and_is_released_once`.

**Found while testing, not caused by G.6** (each worked around in the tests, recorded here for later):
- A record type in the *same file* as the `functions` module that uses it is missing from that module's proof context ("undeclared type"), and from the context of a module that uses the functions without naming the type. A type in a file of its own works. So `DB` goes in its own file in `gsqlite`, and the guide says so.
- In a `program`, `s <- R(x)` where `R` is the program's own routine returning `IO[A]` gives `s` the type `IO[A]` in the verifier (E0199); calling `R(x)` as an action without binding works. And a routine `IO[UNIT]` ending in `IO.print_line` fails the verifier's translation ("cannot assign IO int to IO Unit").

### Step 3: `gsqlite` and `sqlite_notes`
- [x] `gsqlite/native/sqlite` over `rusqlite` (bundled), with `Handle<Connection>`, bound parameters and the JSON row format (D7). The handle holds `Db { conn, message }`, the connection and the text of its last error; `serde_json` reads parameters and writes rows; a parameter not in the row format is 21 (`SQLITE_MISUSE`), an open that fails is 14.
- [x] `gsqlite/src`: `SQLITE`, `DB`, `SQL_VALUE`, the row gateway; verifies 0/0 under `--strict`. Each in a file of its own (Step 2's finding). The encoder joins with `TEXT_FORMAT.join` behind `join_fits`, since `concat` needs a length bound the verifier cannot otherwise see.
- [x] `examples/sqlite_notes`: verifies 0/0; adds, lists and deletes notes; the notes survive a restart. `add` uses `insert ... returning id`; the table has `check (length(text) > 0)`.
- [x] Tests: the example end to end; a SQL error gives `Error(OsError(c))` and `message` gives SQLite's text; a parameter holding `'; drop table notes; --` is stored as text. `tests/sqlite.rs` (2 tests): `gsqlite` under `--strict`, and the example built in place (51 s warm). The errors come from real cases: an empty note breaks the `check` (19, "CHECK constraint failed: length(text) > 0"), and a file that is not a database gives 26 ("file is not a database"); a syntax error (1) takes the same path but the example has no way to send bad SQL.
- [x] Trust report for `sqlite_notes`: exactly the `SQLITE` symbols and `DB`'s release symbol, with `rusqlite` and `libsqlite3-sys` among the crates (this also meets G.7's original acceptance).

**Changed from D7/D8 while building:**
- `exec` and `query` take `params: BYTES`, written by `SQL.params(LIST[SQL_VALUE])`, and `query` gives `BYTES`, read by `SQL.rows`; `message` gives `BYTES`, read by `SQL.text`. A `LIST` cannot cross and `STRING` is not a foreign result. Wrapping them in `IO` routines written in Gardel was not tried: Step 2 found that binding the result of a program's own `IO` routine fails in the verifier.
- The constructors are `SqlNull | SqlInt | SqlReal | SqlText | SqlBlob`, so they cannot clash with other packages' constructors (`Null`, `Text`).
- Rows that are not in the row format give `Error(OsError(70))`: only a broken shim sends them.
- `args` of `main` holds the arguments without the program's name (the example first read it as `argv`).

**Fixed in Step 2's code:** the bindings file of a library's module, rewritten by a client's build, named the library's own types by their internal names (`db: PK7_GSQLITE_DB`), so the file changed with the project that built it. The comments now give the types as the library writes them; `tests/sqlite.rs` checks it.

**Not covered by a test:** a real, a blob or a null crossing end to end (the example stores only integers and text). The shim's `to_json`/`from_json` and `SQL.value` handle all five; a `gsqlite/tests` suite over `:memory:` would cover them, at the cost of a second SQLite build.

### Step 4: Windows full suite, then Linux and ASan
- [ ] The full suite on Windows.
- [ ] Linux in Docker: the handle tests and `sqlite_notes` under ASan with `GARDEL_RUST_PROFILE=dev` and SQLite instrumented (D9), then the full suite.

---

## 4. Risks

- **Build time.** SQLite adds about 2 minutes to every cold build, on each platform, and the Linux run starts cold each time. D10 keeps it to one project; if it still hurts, a shared Cargo target directory for tests is the next step.
- **Release on another thread.** D3 allows a drop on an OpenMP worker. `rusqlite`'s bundled SQLite is built thread-safe (serialized), so closing from another thread is allowed; `Handle::release` must not rely on thread-local state. The guide says so for C shims.
- **The JSON format** is more text than a binary encoding. A query result is limited by memory like any `BYTES`; streaming rows is out of scope.
