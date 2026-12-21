# Phase G.9: Export to C, Detailed Plan

**Status:** Decisions X1 to X10 approved by the user (2026-12-18). Done (2026-12-21): Steps 1 to 3 on Windows, Step 4 on Windows and Linux, with ASan.

**Scope.** G.9 in [`ffi_plan.md`](ffi_plan.md) (§1.7): routines of a `functions` module, marked for export, become a C library with a header, so C, Rust, Python (`ctypes`), Go (`cgo`) and C# (`P/Invoke`) can call verified Gardel code one routine at a time.

**Acceptance:** a package that exports `gjson`'s validator and its canonical writer builds a static library, a shared library and a header. A C program linked against the static library and a Python program loading the shared library with `ctypes` get the same answers as Gardel. A call that breaks a `require` returns a status and names the clause; it never runs the routine. It works on Windows and on Linux, ASan is clean, and calls from several threads at once are correct.

---

## 1. What exists today

| Piece | State |
|---|---|
| C for a `functions` module | `gardelc calc.gdl` on a lone `functions CALC` verifies it and writes `build/calc.c`, with each routine `static` (`CALC__add_capped`) and no `main`; nothing is compiled. |
| Values in C | Scalars are `uint64_t`, `int64_t`, `double`, `bool`, `uint32_t`. `GardelBytes` and `GardelString` are `{data, len, owner}` (a string also has its character count); `owner` is a counted buffer, or `NULL` for text that is never freed (literals, `argv`). |
| Arguments | Borrowed: a routine that keeps an argument takes its own reference (`gardel_bytes_dup`). So a caller's buffer can enter with `owner = NULL`, but a result may then share it (a `slice`), and must not outlive the call. |
| Threads | Each thread gets its allocator state on first use (`TlsAlloc` with a constructor on Windows, `_Thread_local` elsewhere). A thread the caller made is served as well. The state is not freed when that thread ends. |
| Checks in C | G-D5 compiles a foreign routine's `ensure` into a run-time check; `foreign.rs` decides what is checkable (comparisons, `and`/`or`/`not`, calls of compiled routines; no quantifier, no ghost, no unbounded arithmetic) and refuses the rest with `E0505` unless `trusted`. |
| Crossing types | G-D4's table, and `foreign.rs`'s lists of argument and result types. |
| Error codes | `E0501` to `E0510` are used. |

---

## 2. Decisions (proposed)

| # | Question | Proposal |
|---|---|---|
| X1 | **The mark** | A clause `export "C" "<symbol>"` between the signature and `require`, on a routine of a `functions` module: `valid(b: BYTES): BOOL  export "C" "gjson_valid"  do ...`. The symbol must be a C identifier, unique in the build, and is used as written. Only routines with no `IO` in their type, since a library call has no event loop. *Alternative:* derive the name (`gjson_valid` from package and routine): shorter, but a rename in Gardel would break every caller silently. |
| X2 | **What gets built** | When the root of a build is a package (or file) with exports and no program, `gardelc` builds `build/lib<name>.a`, `build/<name>.dll` (Windows) or `build/lib<name>.so` (Linux), and `build/<name>.h`, as it builds `<name>_bin` for a program. `<name>` is the package's name with `-` as `_`. In a client of that package the marks are ignored, and its routines stay `static`. *Alternative:* a subcommand `gardelc export-c`: one more command to learn for what is a different kind of output of the same build. |
| X3 | **Both kinds of library** | Static for C, Rust and Go, which link it in; shared for Python and C#, which can only load one. The shared library exports the marked symbols and the X6 helpers alone (`__declspec(dllexport)` on Windows, `-fvisibility=hidden` and `visibility("default")` on Linux). §1.8's refusal of dynamic loading is about Gardel loading others, and is unchanged. The shared library comes first in the guide, the README and the tests (the user's choice, 2026-12-18): any language loads it, MSVC links it, and a fixed version replaces it without relinking callers; it is linked with `-static-libgcc` (and `-static` on Windows for MinGW's own DLLs), so it is one file. |
| X4 | **Types that cross** | Arguments: G-D4's scalars (`NAT`, `U64`, `I64`, `F64`, `BOOL`, `CHAR`), `BYTES` and `STRING` as `const uint8_t *ptr, size_t len`. Results: those scalars, and `BYTES` and `STRING` as a new buffer (X6). Everything else, `OPTION`, `RESULT`, `LIST`, records, does not cross in this version: encode it as `BYTES`, as G-D4 says for the other direction. |
| X5 | **The C signature** | Every exported function returns an `int32_t` status, and its result goes through a last out pointer: `int32_t gjson_valid(const uint8_t *b, size_t b_len, uint8_t *out)`. Status `0` is success; `1` is a broken `require` (the routine did not run); `2` is an argument out of range: a `STRING` that is not UTF-8, a `BOOL` other than 0 or 1, a `CHAR` that is not a Unicode scalar value, a length past what Gardel's `BYTES` can hold. The out pointer is written only on `0`. The same shape as G-D4's `RESULT` crossing, in the other direction. *Alternative:* return the value and abort on a broken `require`: shorter to call, but a library that ends its host's process for a caller's mistake is not one anyone embeds. |
| X6 | **Memory** | An argument is borrowed for the call: the wrapper copies `BYTES` and `STRING` into a counted buffer on entry, so no result can share the caller's memory, and drops it on return. A `BYTES` or `STRING` result is copied into memory from `malloc` and returned as `{ptr, len}` in a `<name>_bytes` struct; the caller frees it with `<name>_free(ptr)`, never with its own `free`, since on Windows the caller's C runtime may not be the library's. `<name>_failure()` gives the label of the clause that broke on this thread's last status 1, as `"CALC.add_capped.small"`, static text. *Alternative:* the caller passes a buffer and its size: no allocation across the boundary, but every call of a routine whose result size is unknown becomes two calls. |
| X7 | **`require` at run time** | Each `require` clause of an exported routine is checked at entry, in order, by the code G-D5 uses for a foreign `ensure`. A clause that cannot be compiled is the new error `E0511 export_require_unchecked`, unless written `trusted label: expr`; then it is the caller's duty, and the trust report lists it. The routine's `ensure` clauses need no check: the verifier proved them. |
| X8 | **What `require` cannot cover** | A type's range is X5's status 2. An invariant of a module type cannot be broken by a caller, since no module type crosses. Recursion depth, the time a call takes and running out of memory (which ends the process with `Out of memory`, as in a program) are not checked; the header says so. |
| X9 | **Threads** | An exported function may be called from any thread, at the same time: Gardel values are immutable, and the allocator is per thread (§1). The state of a thread the caller made is not freed when the thread ends; one per thread, a few KiB. The header says so. |
| X10 | **Tests** | `tests/export_c.rs`: diagnostics (`E0511`, the mark outside a `functions` module, an `IO` routine, a type that does not cross, the same symbol twice, a symbol that is not a C identifier); `examples/json_check` (exports `gjson`'s validator and canonical writer) built as both libraries; a C caller of the static library, built with `gcc`, over valid and invalid JSON, a broken `require` (status 1 and its label), a `STRING` that is not UTF-8 (status 2), and 8 threads calling at once; a Python caller of the shared library through `ctypes` (Python as in G.8: `python3` or `python`, failing if neither runs). Linux under ASan. |

---

## 3. Steps

Each step ends with the fast suites green, `--stdlib --strict` 0/0, `cargo clippy` with no new warnings and `gardelc fmt --check` clean on changed `.gdl` files; the full suite runs once at the end, then Linux and ASan.

### Step 1: The plan, the spec and the checker
- [x] This plan, approved (2026-12-18).
- [x] Spec §11.7 gains "Export: Gardel called from C": X1 to X9, with the status table. `E0511` in §11.7's table and §13's list; `E0501`, `E0503`, `E0504` and `E0506` widened to exports. §15's grammar gains `ExportClause` and `RequireClause` (`trusted` allowed). The trust report's entry waits for Step 2, which builds it.
- [x] The parser reads `export "C" "<symbol>"` before `require`, and `trusted` on a `require` clause (`RoutineDecl.export`, `trusted_requires`); `gardelc fmt` places the mark as a clause, as `foreign`. `foreign.rs`' `check_exports` (X1, X4, X7).
  - **Codes.** One new code, `E0511 export_require_unchecked`; the rest reuse the foreign codes, whose meaning is the same: `E0501` (a type that does not cross), `E0503` (a mark outside a `feature` section of a `functions` module, with type parameters, on a `foreign` routine or on one of `IO`), `E0504` (a symbol used by another export or a foreign routine; unlike a foreign symbol, an export's may not be shared even with the same signature), `E0508` (a symbol or ABI that is not valid), `E0506` (`trusted` on a `require` of a routine not exported).
  - **Where.** The main build's parser has no line numbers (the existing foreign diagnostics point at line 1), so an export's diagnostics are placed by the word: the mark, the parameter, or the clause's label.
  - `tests/export_c.rs`, 2 tests: an export of every crossing type with a checkable and a `trusted` `require` is accepted and stays formatted; 11 misuses, each alone, give their code at their line.

### Step 2: The C backend and the build
- [x] For each mark: a wrapper with X5's signature that checks the ranges (X5), copies the arguments in (X6), checks the `require` clauses (X7), calls the routine and copies the result out; `<name>_free` and `<name>_failure`.
  - `c11_typed::emit_c11_library` lowers the routines the exports reach into one translation unit, `build/<name>_lib.c`, then a wrapper per export (`emit_export_fn`). In order: `out` NULL, then each argument's range (a pointer NULL with a length, a `BOOL` over 1, a `CHAR` that is not a scalar value, a `STRING` that is not well-formed UTF-8: no overlong form, no surrogate, nothing past U+10FFFF), all status 2; then the copies; then the `require` clauses that are not `trusted`, lowered as G-D5 lowers a foreign `ensure`, each failing with status 1 after setting the thread's label and releasing the copies; then the call, and the result written through `out`.
  - The label is a `_Thread_local`. A library is compiled with `-DGARDEL_LIBRARY`, which keeps the runtime's per-thread state in a `_Thread_local` on Windows too: the faster TLS slot is one of the 64 a process has, and a host may have used them all.
- [x] The header `<name>.h`: the `<name>_bytes` struct, each function with its contract as a comment, and X8's and X9's limits.
- [x] The build (X2, X3): `gcc -c`, `ar` for the static library, `gcc -shared` with the export attributes for the shared one, on Windows and Linux. The trust report lists the exports and any `trusted` `require`.
  - `src/c_export.rs`. The shared library: `-DGARDEL_SHARED -shared -static-libgcc`, with `-static` on Windows and `-fPIC -fvisibility=hidden` elsewhere; no `-fopenmp`, so a call runs on its caller's thread. On Windows the DLL depends on the system's C runtime (`api-ms-win-crt-*`) and `KERNEL32` alone, and exports the marked symbols and the two helpers alone. `[native]` C shims are compiled into both libraries; Rust shims are not supported in a library yet (the link fails with `E0401`).
  - Built after the proofs, like an executable, and skipped when both are newer than the C file and the `[native]` inputs ("C libraries up to date"). A root with a program builds no library, and a client of a package with exports sees ordinary routines.
  - The trust report: an `export` line per routine with its symbol and place, its `trusted` `require` clauses, `exports` in the JSON (an empty list in every package without), and a count of exports in the totals line only when there are some.
  - `tests/export_c.rs` gains a third test: a package with 4 exports builds both libraries and the header; a second build has nothing to do; a C caller of the static library gets each status, the label, and results that do not share its buffers; the trust report lists the exports. Step 3 adds the shared library from C and Python, threads, and `examples/json_check`. Linux waits for Step 4.

### Step 3: `examples/json_check` and the tests
- [x] `examples/json_check`: `JSON_CHECK.valid(b: BYTES): BOOL` and `JSON_CHECK.canonical(b: BYTES): BYTES` (requires `b.length <= 4194304`, `JSON.parse`'s limit, to show a `require` crossing), with `README.md`.
  - `canonical` gives empty bytes for an input that is not JSON, which no JSON text is. It verifies under `--strict`. Beside it, `caller.c` (standard input to canonical JSON, or `--self-test`: each status, the label, and 8 threads of 2000 calls each, each checked) and `caller.py` (`ctypes`, each status).
- [x] `tests/export_c.rs` (X10). The guide: a section "Calling Gardel from C" after "Calling C: Foreign Routines". CHANGELOG.
  - A fourth test, `json_check_is_called_from_c_and_python`: `json_check` built under `--strict`; `caller.c` built with `-Wall -Werror` against the shared library, then the static one, each passing `--self-test`; the shared one writes a document canonically and exits 1 on one that is not JSON; `caller.py` passes. The diagnostics of X10 were Step 1's test, and the static library's statuses (a `STRING` not UTF-8 among them) Step 2's. Two libraries in one program (§4) is not tested.
  - The guide section closes §13, before §14 "Reactive Programs", with the C and Python calls; the Linux ASan run wraps `gcc`, so the callers are instrumented with the library.

### Step 4: Windows full suite, then Linux and ASan
- [x] The full suite on Windows, on `ae60b15`: 709 tests (260 unit, 449 integration), 708 passed; only gtui's frame timing failed under the suite's load (23.6 ms against 16), and alone it passes. The run took 1190 min, not ~220: the machine was short of memory and spent 7.6 h in standby, `api_gateway` alone 15 h; no test failed for it.
- [x] Linux in Docker (gcc 13.3, Python 3.12.3), on `ae60b15`. Under ASan, with the system allocator: `export_c` 4/4, 7 `gcc` calls instrumented (the libraries, 2 of them shared, and the C callers), `python3` run with `libasan` preloaded so `ctypes` loads the instrumented `.so`, no report, 48 s. This was the first build of the `.so` on Linux. The full suite: `--stdlib` and the 20 examples 0/0 under `--strict`, `json_check` among them; 710 tests (one more unit test runs on Linux), 709 passed, and only gtui's frame timing failed (32.7 ms against 16, under load); alone it passes at 11.2 ms.

---

## 4. Risks

- **Two runtimes in one process.** Two Gardel libraries linked into one program each bring the runtime. Its symbols are `static`, so the static libraries link side by side, but this is not tested in G.9; a test with two libraries is Step 3's if it is cheap.
- **MinGW and MSVC.** The libraries are built by MinGW `gcc`. A MinGW static library is not reliably linked by MSVC's `link.exe`; the shared library is, through the C ABI. The guide says to use the `.dll` from MSVC, and the tests do not cover MSVC (CI has no MSVC toolchain).
- **`exit` inside a library.** Out of memory ends the process, as in a program (X8). Making it a status would touch every allocation; not in G.9.
- **Proof time.** None expected: the wrappers are C, and the `require` checks reuse G-D5's compiler; nothing new is proven.
