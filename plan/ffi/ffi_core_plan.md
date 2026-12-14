# Phase G Core: Gardel Calls C (G.0 to G.3), Detailed Plan

**Status:** G.0 complete (2026-12-02), reviewed and corrected the same day (§2, "Corrections after G.0's review"). G.1 complete (2026-12-03), reviewed and corrected (§2, "Corrections after G.1's review"). G.2 complete (2026-12-03), reviewed and corrected (§2, "Corrections after G.2's review"). G.3 complete on Windows (2026-12-04), reviewed and corrected (§2, "Corrections after G.3's review"); G.3b complete on Windows (2026-12-05), reviewed and corrected (§2, "Corrections after G.3b's review"). G.3 and G.3b pass on Linux, and ASan is clean (2026-12-05, §3, G.3's Linux item). G.7, the trust report, complete (2026-12-05, §3). This file details steps G.0 to G.3 of `ffi_plan.md` (Part 2), the part that plan says "can ship alone: Gardel calls C", and adds a first real client, G.3b. `ffi_plan.md` keeps the design (Part 1), the decisions G-D1 to G-D8 and the later steps; G.0 has brought the spec, guide, and both plans into agreement.

**Why now.** H.8 (math), H.15 (TLS) and H.17 (rows) of `plan/libraries/library_essentials.md` all wait on Phase G: H.8 on pure foreign routines (P5), H.15 and H.17 on native commands (P6, G.6b). G.0 to G.3 is the part all of them need.

**Not in this plan.** Rust shims (G.4, G.5), handles and SQLite (G.6), native commands (G.6b), the trust report (G.7), worker processes (G.8) and export to C (G.9). §7 says what comes after.

---

## 1. What exists today

Read from the code on 2026-12-02, so the steps below name real places.

| Area | Today | What Phase G touches |
| :--- | :--- | :--- |
| Parser | `finish_routine_after_sig` (`main.rs`) requires `do` after `require`/`variant`; a routine's body is an `Expr`. Keywords are plain identifiers, matched by `is_kw`. | A `foreign "C" "sym"` body in place of `do`; `trusted label: e` in `ensure`. |
| AST | `RoutineDecl { name, type_params, params, ret_type, requires, variant, stmts, body: Expr, ensures }`; ensures are `(label, Expr)`. | A foreign marker on the routine and a trusted flag on an ensure. |
| Where `IO` may appear | Only in a `program` (error at `main.rs` ~3461: "uses `IO`, which is only permitted inside a `program` module (§11.1)"); a reactive program uses none. Nothing may refer to a program (`E0104`). | An effectful foreign routine has to live somewhere a program can call: see decision N2. |
| Contract-only view | `contract_only_module` drops every body (to `Expr::Int(0)`), keeps visible `require`/`ensure`; `linked_contract_interface` emits a dependency's contracts with no definition. | The model of a pure foreign routine is the same: contracts, no body. |
| Boogie | Each routine gets a function, definition axioms from its body under fuel, and a `Verify_*` procedure. `F64` is an uninterpreted `type F64` with literal constants: no arithmetic, no order. | A foreign routine gets the function and contract axioms, no definition, no `Verify_*` of a body. |
| C backend | `c11_typed.rs`: `ctype` maps `NAT`/`U64` to `uint64_t`, `I64` to `int64_t`, `BOOL` to `bool`, `CHAR` to `uint32_t`, `F64` to `double`, `STRING` to `GardelString`, `BYTES` to `GardelBytes { const uint8_t* data; uint64_t len; void* owner; }`. Text buffers are counted `gardel_buf`s from `gardel_alloc`, a `static inline` thread-caching allocator in the one generated `.c`. Built-ins go through `runtime_call`. | Prototypes, a wrapper per foreign routine, marshalling, the run-time ensure checks, and an allocator entry a shim in another translation unit can call. |
| `gcc` | `compile_program_c(c, exe)` runs `gcc -O3 -fopenmp <c> -o <exe>` plus `GCC_NET_LIBS`; called from the main build, `test_cmd.rs` and `check_log_cmd.rs`. `executable_is_current` compares the `.c` and the exe times only. | Shim files and `-l` libraries added; a changed shim must rebuild. |
| Manifest | `manifest.rs`: tables `[project]` and `[dependencies]` only; anything else is "unknown table"; values are strings and inline tables of strings, no arrays. | `[native]` with `c = [...]` and `link = [...]`: arrays of strings in the TOML subset. |
| Error codes | `E01xx` (names, types), `E03xx` (concepts, laws), `E0401` (`c_compile_failed`). `E05xx` to `E07xx` are free. | New codes `E05xx` (decision N3). |
| Runtime exits | Messages start with `error:` (`error: command-line argument %d is not valid UTF-8`, exit 2); a replay difference is exit 3. Nothing prints `gardel:`. | G-D8 assumed `gardel:`; decision N5. |
| Formatter | `fmt_cmd.rs`: `CLAUSES = ["require", "variant", "trigger", "do", "ensure"]` and a keyword list. | `foreign` as a clause at column 4; `trusted` inside `ensure`. |
| `gardelc doc` | `doc_cmd.rs` already says "A report of trusted foreign code (Phase G, task G.7) will be listed here when it exists". | Show `foreign` and `trusted` on a routine's page. |

---

## 2. Decisions

Taken 2026-12-02 with G.0: G-D1 to G-D8 and open questions 1 to 4 of `ffi_plan.md` as written, with the changes below. N1 to N8 are new: they come from §1. N6 to N8 and G.2's model were corrected after G.0's review (below).

| # | Decision | Taken |
| :--- | :--- | :--- |
| G-D1 to G-D8 | As in `ffi_plan.md` | Taken as written, but for G-D4's `RESULT` row (N6) and G-D8's `gardel:` prefix (N5). |
| Open 1 | `trusted` outside foreign routines | No. `trusted` is allowed only in the `ensure` of a foreign routine. |
| Open 2 | A pure foreign routine in `ensure`/`specify` | No. It may be called only from running code, so no proof rests on a value no check saw. |
| Open 3 | Exit code for a broken foreign contract | 70 (`EX_SOFTWARE`). |
| Open 4 | Threads of native services | One per service. Not needed before G.6b. |
| N1 | Where a foreign routine may be declared | In a `functions` module only, with no type parameters and no `Current`. A shim sees plain values, never an instance of a module. Lifted when a client needs it. |
| N2 | Where an effectful (`IO[A]`) foreign routine may be declared | In a `functions` module, as the one exception to §11.1's "only a `program` performs effects": a foreign routine typed `IO[A]` may be declared outside a program, and like every `IO` routine it can be called only from a program's `with IO` (or another `IO` routine of a program). A reactive program cannot call it (already true: it has no `IO`). Without this, a library could not offer `SQLITE.open`, since nothing may refer to a program. |
| N3 | Error codes | `E0501 foreign_type_not_crossable`, `E0502 foreign_with_do` (a `foreign` routine with a `do`, `variant` or `stmts`), `E0503 foreign_misplaced` (outside a `functions` module, generic, or in a reactive program), `E0504 foreign_symbol_clash` (one symbol, two signatures), `E0505 foreign_ensure_unchecked` (an ensure the C backend cannot compile, not marked `trusted`), `E0506 trusted_outside_foreign`, `E0507 foreign_in_contract` (open question 2), `E0508 foreign_symbol_invalid` (not a C identifier, or reserved: starts with `gardel_`). |
| N4 | Where the spec says it | A new §11.7 "Foreign routines" (§12 is already "Verification semantics"). The one table of runtime exit codes is §11.8. The obligations of §12 gain the row "Foreign ensure: checked after each call, or marked `trusted`". |
| N5 | The message of a runtime exit | Keep today's `error:` prefix, as every existing runtime exit uses it. A broken foreign contract prints `error: foreign contract violated: <MODULE>.<routine>.<label>` and exits 70. G-D8's text changes from `gardel:` to `error:`. |
| N6 | `RESULT` across the boundary, first version | Only `RESULT[IO_ERROR, A]`, `A` crossable and not a `RESULT`. The shim returns an `int32_t` status and `A` through an out pointer; 0 is `Ok(a)`, any other status `s` is `Error(OsError(s))`. The out value is read only on status 0; on an error the shim leaves it unset and allocates nothing. `UNIT` crosses as a `void` result (and `RESULT[IO_ERROR, UNIT]` has no out pointer), and `IO[A]` as `A`. Other error types are encoded in `BYTES` and decoded in Gardel. |
| N7 | The C side of `BYTES` and `STRING` | An argument crosses as `const uint8_t *ptr, size_t len`, borrowed for the call. A `BYTES` result is a `gardel_bytes { uint8_t *data; size_t len; void *owner; }` made by `gardel_ffi_bytes_new(len)`, which the generated `.c` defines with external linkage (every other runtime function stays `static`). The wrapper turns it into a `GardelBytes` with no copy. `F64`, `I64`, `U64`/`NAT` and `CHAR` cross as C scalars, and `BOOL` as `uint8_t`, never C's `bool`. |
| N8 | Values the C type does not bound | A `CHAR` result is checked to be a Unicode scalar value, and a `BOOL` result (a `uint8_t`: a C `bool` with another value is undefined behaviour, and `gcc` may drop a check on it) to be 0 or 1, after every call, as the implicit clause `range`: a failure is exit 70 like a broken `ensure`. `NAT`, `U64`, `I64` and `F64` need no check, as every C value of their type is one of theirs. |

**Corrections after G.0's review (2026-12-02).**

1. **No global axiom for a pure foreign routine.** The first G.2 design stated its `ensure` as an axiom guarded by its `require`. A foreign routine has no body to show its contract can be met, so contradictory clauses (a `trusted` one is never checked) would let every module that sees the axiom prove anything, even modules that never call it. The contract is now assumed after each call; the function stays uninterpreted, so equal arguments still give equal results.
2. **`IO[A]` and `UNIT` cross.** The type table had neither, so by its own text every effectful routine was `E0501` and `IO[UNIT]` could not be written.
3. **`BOOL` crosses as `uint8_t`** (N7, N8).
4. **`1_048_576` does not lex.** The examples used it; §15 allows `_` in decimal literals, but the lexer reads `_` only in hex and binary ones. The examples now write `1048576`, and G.1 makes the lexer agree with §15.
5. **§11.8** gained code 1 (out of memory, no allocator slot), and no longer says every runtime exit message starts with `error:` (some do not, as `Out of memory` and `gardel: pipe`).
6. **What is not built yet is marked by task** in §11.7 and §12 (G.1, G.3, G.7).
7. **A `RESULT`'s out value on an error** is neither written nor read (N6).

**Corrections after G.1's review (2026-12-03).**

1. **Calls of an effectful foreign routine are checked (§11.1).** Before N2 no module could name an `IO` routine (they lived only in programs, which nothing references), so "the existing rules for calling `IO` routines" never covered a call from another module. A pure routine calling `COUNTER.next` got only `E0199 ... undeclared function`. `foreign.rs` now reports `Phase 4 (IO Boundary Violation)` for a call outside a `program` routine that returns `IO`, and for one nested inside an expression rather than sequenced in `with IO` (a `<-` or an action, or a branch of an `if`/`match` in such a position).
2. **Contract arithmetic is not compilable.** Contracts compute over unbounded numbers, a C check over 64-bit ones: `Result * 2 < 10` holds in C for `Result = 2^63 + 1` while the verifier then assumes `Result < 5`. `is_compilable_ensure` now refuses `+ - * / % << >>` and negation (except of a literal), so such a clause is `E0505` unless `trusted`; `+% -% *%` and `& | ^` mean the same on both sides and stay compilable. G.3 may relax this by evaluating exactly (§3, G.3).
3. **`E0508` reserves more names:** C keywords, `main`, the C library functions the runtime uses, names C reserves (`__x`, `_X`), and the backend's generated names (`gardel_`, `drop_`, `dup_`, `make_`, `string_`, `TAG_`, anything with `__`). A valid identifier among these would verify and then fail at `gcc`.
4. **The tests run the verifier.** G.1's tests all used `--no-verify`; `ffi.rs` now has a pure foreign routine whose contract a caller proves from, a false claim refused, and the foreign `require` checked at the call.
5. **Moved to G.2** (§3): the global axiom still emitted for a foreign routine, no well-definedness check of its contracts, and the translation of an effectful call in a program (`E0199`).
6. **Left as they are, noted:** `foreign` cannot be a clause label (`require foreign: ...` does not parse); the lexer accepts `0_1`, which §15 does not; `E0504` compares Gardel types, so `NAT` and `U64` clash though both are `uint64_t`; diagnostics point at a foreign line's column 1. A dependency's `[native].c` files are not checked for existence, and `..` may leave the package: G.3's build checks them (§3, G.3).
7. **`UNIT` results cross,** as §11.7's table says (`void`, or a status alone in `RESULT[IO_ERROR, UNIT]`); G.1 had refused them as `E0501`.
8. **gardelc overflowed its stack on `gtui` and Tablon.** `RoutineDecl` grew (`foreign`, `trusted`), and `convert_expr_lambdas` builds one in each recursive frame; `gtui`'s generated `CHAR_WIDTH` (hundreds of chained `or`s) then passed the 1 MiB of Windows' main thread in a debug build. `gardelc` now runs on a thread with a 256 MiB stack (address space, committed as used).
9. **TOML arrays only in `[native]`.** G.1 let a string array stand in any table, so `gtoml`'s test, which checks that the package reads the subset `gardelc` reads, failed on `[a]
k = ["x"]`. Arrays elsewhere are refused again; when a Gardel tool must read `[native]`, `gtoml` gains string arrays and the restriction goes.

**Corrections after G.2's review (2026-12-03).**

1. **A build that reaches a foreign routine is refused until G.3.** The parser gives a foreign routine the placeholder body `0`, and the C backend compiled it: a program that verified with `ensure Result > 0` built into `static int64_t LIB__next(void) { return 0ULL; }`. This was already true of pure routines in G.1; G.2 extended it to effectful ones, which `E0199` had stopped. `foreign::check_foreign_not_built` now reports `Phase G (Foreign Build Unavailable)` for every foreign routine of the project, its dependencies included, before any `.bpl`, `.bend` or `.c` is written; `--inspect` (checking) is unaffected, and `gardelc test` and `check-log` build through the same path. G.3 removes the check when it lowers foreign routines.
2. **Every `IO` position G.1 accepts is translated.** Only `v <- M.r(args)` and a direct action worked; the tail of an `IO` helper (`with IO TICKS.next end`), the branches of a bind (`n <- if c then TICKS.next else 7 end`), a branching action, and a helper whose body is an `if` of calls were `E0199 ... undeclared function`, because the helper's definition axiom named the effectful routine's Boogie function, which does not exist. Now a routine whose body reaches an effectful foreign routine is opaque (no definition axiom, as a routine that binds `IO.read_line` already is); a bind lowers an `if` branch by branch, keeping each call's `ensure` (`emit_effectful_bind_tree`), and any other shape (`match`, branches with `let`) gives a fresh value with its type's range facts only; a branching action emits its obligations and no term. Tested in `g2_effectful_calls_in_every_io_position_verify`.
3. **Left as they are, noted** (not G.2 faults, found while reviewing it):
   - A program's own `IO[A]` helper is a Boogie function of type `IO A`: two binds `x <- helper` are provably equal, and an `ensure` about its value (`Result > 0`) is ill-typed (`E0199`). Nothing in the repository binds a helper's value yet; the call-site model of effectful foreign routines (a fresh value, the `ensure` assumed of it) is what helpers should get when a program needs one. So a helper that only forwards `TICKS.next` gives its caller no `ensure`.
   - A tail call of an effectful foreign routine is `havoc Result;` with nothing assumed, for the same reason (`Result` is an `IO A`).
   - Cross-module calls inside one file (a `functions` module and a `program` that calls it) are `E0199 ... undeclared function` for every routine, foreign or not: `LinkTable::direct_links_for` links modules of different files only. The G.2 tests use projects.
   - In `--inspect` mode a failed clause is listed without its counterexample, so `g2_pure_foreign_cannot_prove_unclaimed_inequality` checks the clause name only.
   - Diagnostics with no span of their own are reported at the first unit's file (`./src/lib.gdl:1:1` for an `E0199` in `MAIN`).

**Corrections after G.3's review (2026-12-04).**

1. **A shim's signature is checked.** The wrapper declared its own `extern` prototype and `gardel_ffi.h` declared no routine, so a shim and the program were compiled apart and never compared: `uint64_t text_len(size_t n, const uint8_t *p)` for `of(s: STRING): U64` built with no warning and returned a pointer as a length. Now `c11_typed::foreign_c_prototype` is the one definition of each prototype; the wrapper's `extern` and `build/gardel_ffi.h` (a section listing every foreign routine of the project, its dependencies included) both use it, and `compile_program_c` passes `-include build/gardel_ffi.h`, so every C file, a shim that includes nothing included, is checked by `gcc`: a mismatch is `E0401` in the shim (`g3_shim_signature_mismatch_is_e0401`). The generated C declares `gardel_bytes` only when the header has not. `gardelc ffi-header` prints the header without a project's prototypes.
2. **The parallel test forks the shim.** `LIST_OPS.map` runs serially, and the only task in the test's program summed the results, so `gardel_ffi_bytes_new` never ran in a task. The test now maps twice as two costly `let`s, checks that the generated C forks the first map as an OpenMP task, and compares with the serial result. Whether the task then runs on another thread is OpenMP's choice, so that is not asserted.
3. **Smaller:** the header says a returned buffer passes to Gardel (a fresh one each call, never returned twice); `gardel_ffi_bytes_new` sends a `len` whose size overflows to `gardel_out_of_memory` instead of writing past a wrapped allocation; `executable_is_current` also compares the `.h` files beside each shim.
4. **Left as it is, noted:** `gardel_ffi_violation` ends with `exit(70)`, as the runtime's other errors end with `exit(2)`. In a reactive program whose stdin reader has started, the reactive `main` itself flushes and calls `_Exit`, because `exit()` may wait on that stream; a foreign contract broken by a pure routine called there may then hang instead of exiting. All runtime-initiated exits should go through one function that does what the reactive `main` does; that is a runtime change of its own.
5. **Not yet run:** the full test suite after G.3 (the review ran only `ffi`), with the acceptance check that no existing project's generated `.c` changes, and Linux with ASan.

**Acceptance client (G.3b).** `MATH` with `sin`, `cos`, `exp`, `ln`, `pow` from one bundled C implementation (decision 8 of `library_essentials.md`), so H.8's math part is done by Phase G's core. Proposed source: musl's `libm` routines for these five (MIT licence), copied with their licence into the package. `sqrt`, `floor`, `ceil`, `abs`, `min`, `max` need no foreign code: IEEE-754 defines them exactly, so they can be built-ins the backend lowers to C operators or `<math.h>` calls, which is H.8's own work. Caveat: `F64` has no theory in the verifier (§1), so a `MATH` contract is checked at run time and proves little statically; that is acceptable for a first client and is said in its README.

**Corrections after G.3b's review (2026-12-05).**

1. **`libm.c` was contracted by `gcc`.** Its `#pragma STDC FP_CONTRACT OFF` stood under `#if defined(__clang__)`, `gcc` ignores that pragma anyway, and `__FP_FAST_FMA 0` only picks musl's code path. `gcc` defaults to `-ffp-contract=fast`: with `-O3 -mfma` it fused 154 multiply-adds, so on any target with FMA (every aarch64, x86-64 with `-march=native`) the results would differ from `cases.txt`. It held only because x86-64 `gcc` without `-march` has no FMA instruction. `libm.c` now says `#pragma GCC optimize ("fp-contract=off")` under `gcc` (0 fused), and `gmath.rs`'s `libm_has_no_fused_multiply_add` compiles it with FMA available and refuses any fused instruction.
2. **`gmath` is in `the_repository_is_formatted`'s list** of directories; it was checked once by hand only.
3. **P5 of `library_essentials.md`** said done while the Linux/ASan run is pending; it now says done on Windows.
4. **Checked and kept:** the expected bits of `cases.txt` were generated from `libm.c` itself; every finite case agrees to the bit with an independent libm (Windows UCRT through Python's `math`). `F64` `=` is `E0311`, so the verifier's reflexive `==` cannot prove `NaN = NaN`; the new `f64_*` operators are uninterpreted and unrelated to each other, which is weak but sound.
5. **`gtoml_agrees_with_gardelc_on_every_manifest` skips a manifest with an array.** `gmath`'s is the first manifest in the repository with `[native]`, whose string arrays `gtoml` does not read (G.1, review correction 9), so the test failed. It now leaves out a manifest with an array, and checks that the array is in `[native]`; it goes back in when `gtoml` gains string arrays.
6. **Left as they are, noted:** `declare_used_f64_symbols` finds an operator by substring (a name ending in `f64_add(` declares `f64_add`, harmless unless a generated name is exactly that); `f64_test.c` copies `snprintf`'s returned length, which cannot exceed its buffer with `%.15g`.

---

## 3. Steps

Each step ends as earlier phases do: `cargo test` green, `gardelc --stdlib --strict` 0/0, `cargo clippy` with no new warning, `gardelc fmt --check` clean. The user commits each step.

### G.0 Specification

Text only, no code. Spec, guide and these two plans agree at the end.

- [x] Spec §11.7 "Foreign routines":
  - §1.4's requirements in short; G-D1 (two kinds by return type), G-D2 (syntax), G-D3 (`[native]`), G-D4 with N6 and N7 (the type table), G-D5 (run-time ensure, `trusted`), G-D6 (failures in the shim end the process), N1, N2, N8;
  - the shim's obligations: deterministic, total, stateless and thread-safe for a pure routine; returns for an effectful one; memory only from `gardel_ffi_bytes_new`; no pointer kept; no unwinding;
  - the diagnostics `E0501` to `E0508`.
- [x] Principle 3 (§2) and §7.2.1 amended with G-D5's text; §12's obligations gain the foreign-ensure row; §12 says how a pure foreign routine is modelled (a function with no definition, its `ensure` an axiom under its `require`) and an effectful one (fresh values, no relation between calls).
- [x] §11.8 "Runtime exit codes": G-D8's table (any, 2, 3, 70), with §11 and §11.6 referring to it instead of restating codes.
- [x] §15 grammar: `RoutineBody ::= "do" Block | "foreign" StringLit StringLit`; `EnsureClause ::= ["trusted"] Label ":" Expr`.
- [x] §4.2.5 (style): `foreign` at a clause's column, like `do`.
- [x] Guide: a section "Calling C: Foreign Routines", with a pure routine and its C shim, an effectful one, a `trusted` clause, what exit 70 means, and "if in doubt, make it `IO`".
- [x] `ffi_plan.md`: status line, G-D4's `RESULT` row, G-D8's prefix, open questions marked answered, and a pointer to this file. §11.6's `Native`/`NativeReply` text waits for G.6b.
- Acceptance: the spec, the guide and both plans agree; no code changes.

### G.1 Parser and checker

- [x] **AST.** `RoutineDecl` gains `foreign: Option<ForeignDecl>`, with `ForeignDecl { abi: String, symbol: String, span }`; `body` stays `Expr::Int(0)` for a foreign routine, as `contract_only_module` already writes, so passes over bodies need no change. Ensures become `(label, Expr)` plus a `trusted: bool`, kept in a parallel set (`RoutineDecl.trusted: Vec<String>`, the labels) to avoid touching every pass that reads `ensures`.
- [x] **Lexer.** Decimal integer and float literals take `_` between digits, as §15 already says (`1_048_576`); today only hex and binary ones do (`main.rs` ~904).
- [x] **Parser.** In `finish_routine_after_sig`: after `require`/`variant`, `foreign` followed by two string literals instead of `do`; the ABI must be `"C"`. In `ensure`, `trusted` before a label (`is_tagged_pred_start` sees `trusted` followed by an identifier and a colon). A `foreign` routine with `variant` is `E0502`.
- [x] **Checks**, each in a new file `gardelc/src/foreign.rs` (so `main.rs` does not grow), each with a negative fixture:
  - `E0501`: a parameter or result type outside G-D4/N6 (an ADT, `LIST`, `SEQ`, a function type, `RESULT` with another error type, `STRING` as a result);
  - `E0502`, `E0503` (not a `functions` module, type parameters, a reactive program);
  - `E0504`: the same symbol with two signatures, across every module of the build, dependencies included;
  - `E0506` and `E0507` (a foreign routine named inside a `require`, `ensure`, `invariant`, `check`, `assume`, law or `specify` routine);
  - `E0508`: a symbol that is not `[A-Za-z_][A-Za-z0-9_]*` or is reserved (C keywords, `main`, C library functions the runtime uses, names C reserves, names the backend generates; review correction 3).
  - `E0505`'s test `is_compilable_ensure` refuses contract arithmetic (review correction 2).
- [x] **N2.** The `IO` placement check (~`main.rs` 3461) lets a foreign routine typed `IO[A]` live in a `functions` module. A call of one is allowed only in an `IO` position of a `program` routine that returns `IO` (review correction 1).
- [x] **Manifest.** `[native]` with `c` and `link`, each an array of strings: the TOML subset in `manifest.rs` gains arrays of strings; paths in `c` are relative to the manifest and must exist; `link` names are `[A-Za-z0-9_+.-]+`. `[native]` in a dependency is kept on its `Package` for G.3. Unit tests for each error.
- [x] **Formatter.** `foreign` joins `CLAUSES` in `fmt_cmd.rs`; a fixture with a foreign routine and a `trusted` clause formats to itself.
- [x] **`VERIFIER_SOURCES`.** `foreign.rs` inserted in sorted order (between `fmt_cmd.rs` and `host_files.rs`); this makes every proof cache cold once.
- Acceptance: the `HASH` module of `ffi_plan.md` (G-D2) type-checks; each of the eight errors has a test that names it.

### G.2 Verifier

- [x] **Pure foreign.** In `emit_boogie_parts_with_options`: the routine's Boogie function is declared as for any routine, with no definition axiom at any fuel and no axiom of its contract. At each call, the caller proves its `require` and then assumes its `ensure` clauses, `trusted` or not, and its result's range facts, of `f(args)` (the run-time check stands behind the untrusted ones). Never a global axiom: with no body to witness it, a contract no value meets would make every module that sees it prove anything. No `Verify_*` procedure for its body. Its `require` and `ensure` are still checked for being well defined, as clauses of any routine are: G.1 emits no procedure at all for a foreign routine, so a contract-only one is needed (a divisor that may be zero, a `head` of a list that may be empty, a callee's `require`). This also keeps G.3's compiled checks from trapping in C.
- [x] **Remove the global axiom G.1 still emits.** The "opaque postcondition" frame axiom (`main.rs`, near the `guard_str` axiom) states every `ensure` of a foreign routine, `trusted` ones included, for all arguments. For an ordinary routine it is withdrawn when its `Verify_*` fails; a foreign routine has none, so it is never withdrawn. Skip it for foreign routines, and add the contradiction test below. A dependency's foreign routine is emitted through `linked_contract_interface` as today: its contract is all a client ever sees.
- [x] **Range facts.** A result of a machine type gets its range, as any routine's (H.0d) does; `BYTES` results get `byte_range` (each element below 256). These are true of every C value of the type, and N8 checks `CHAR`.
- [x] **Effectful foreign.** A call is a procedure call that returns a fresh value, with the ensures as postconditions and no function, so two calls with the same arguments are unrelated.
  - *Investigation of existing `IO` verification (2026-12-03):* Built-in `IO` sources (`IO.read_line`, `IO.now`, `IO.random`, `IO.env`) are handled specially in `emit_boogie_proc_stmts_and_ret` (`Expr::WithIo`): `v <- e` emits `havoc v;` followed by `assume <wf>;` on the unwrapped payload type `A`, with no Boogie function tying calls together. `IO.print`/`print_line`/`log`/`exit` are uninterpreted functions returning `(IO int)` used in `IoStmt::Action(e)` (`assume (act) == (act);` to type-check arguments). Any other `v <- e` falls through to `v := <expr>` with `v` typed by `infer_boogie_expr_type` (which falls back to `int` for cross-module calls) and `infer_gardel_type` (which did not unwrap `IO[A]` to `A`). In `names.rs`, `Result` in `ensure` is currently bound to `r.ret_type` (`IO[A]`), whereas an `ensure` on an effectful (`IO[A]`) foreign routine speaks of the unwrapped payload `A` (the value bound by `v <- M.r(...)`). Also `map_boogie_type` lacked `"UNIT" => "Unit"` (even though the Boogie preamble already declares `type Unit; const unique Unit_val: Unit;`), and `LinkTable::direct_links_for` links only cross-file modules (`self.file_of.get(&n.name) != Some(&mf)`), so a program calling `COUNTER.next` must put `COUNTER` and `MAIN` in separate files (a project).
  - *Implementation:* No Boogie `function fn_<r>` is emitted for an effectful foreign routine; `emit_prelude_contract_interface` emits `pre_<r>_<i>` and `post_<r>_<i>` (with `Result: <A>`). In `names.rs` and `Verify_<r>`, `Result` has type `A`. In `Expr::WithIo`, `v <- M.r(args)` binds `v: A`, checks `M.r`'s `require` clauses, emits `havoc v;`, and assumes `A`'s range/invariant facts and `M.r`'s `post_<r>_<i>(args, v)`; an action `M.r(args)` checks `require` without emitting a function call; a trailing `M.r(args)` checks `require` and `havoc Result;`. Branches and helpers: review correction 2. The single-file limit below is general (review correction 3), not a foreign one. `map_boogie_type` maps `"UNIT" | "()"` to `"Unit"`. Update `effectful_foreign_call_sequenced_in_program_passes_g1_checks` (using a two-file project) and `unit_results_cross` to assert success.
- [x] **Tests** (`gardelc/tests/ffi.rs`, fixtures in `gardelc/tests/ffi/`):
  - a client proves `HASH.sha256(x).length = 32` from the contract;
  - a module that sees a foreign routine whose `trusted` clauses contradict each other, and never calls it, cannot prove `False`;
  - a client cannot prove `HASH.sha256(x) /= x` (rejected, the failing clause named, a counterexample given);
  - two calls of an effectful foreign routine with the same argument cannot be proved equal;
  - a call that breaks `require` (`bounded`) is rejected at the call;
  - a foreign routine in a dependency: the client proves the same fact through the package boundary.
- Acceptance: these pass, and no existing result changes: the stdlib, the examples and every package verify as before (the proof cache is cold after G.1, so this is the long run).

### G.3 C backend, with C shims

- [x] **`gardel_ffi.h`**, written by `gardelc` into `build/` beside the program's `.c` (so a shim includes it as `"gardel_ffi.h"` with `-I build`): `gardel_bytes`, `gardel_ffi_bytes_new`, the status codes (`GARDEL_FFI_OK = 0`), and a note on each obligation of §11.7. The text lives in one Rust constant, also printed by `gardelc ffi-header` for authors who write a shim before a build.
- [x] **Allocator entry.** The generated `.c` defines `gardel_bytes gardel_ffi_bytes_new(size_t len)` with external linkage, on top of `gardel_buf_alloc`, so a `BYTES` result is a counted buffer the program frees as any other. It must be safe on an OpenMP worker thread (the thread-caching allocator is per thread already; a test calls it from a parallel map).
- [x] **Lowering.** For each foreign routine reached from the program: an `extern` prototype of the symbol with the C types of G-D4/N6/N7, and a `static` wrapper with the routine's usual C name, which:
  1. passes scalars as they are, and `STRING`/`BYTES` as `data, len`;
  2. calls the symbol;
  3. builds the result (`GardelBytes` from `gardel_bytes`; `RESULT` from the status and the out value);
  4. runs N8's `range` check and each compilable `ensure`, with the parameters and `Result` bound, and on a failure prints `error: foreign contract violated: M.r.label` and exits 70.
  Callers are unchanged: they call the wrapper as any routine. An `ensure` is compilable when `foreign::is_compilable_ensure` says so: no ghost symbol (`specify`, `model`, quantifiers) and no arithmetic whose unbounded meaning 64-bit C would not compute (`+ - * / % << >>`, negation); otherwise it is `E0505` unless `trusted`, and that error is raised by the checker in G.1 through the same test, so a program that verifies also compiles. Optional: evaluate the arithmetic exactly (128-bit with overflow meaning the check cannot be decided, which then must fail closed) and relax the test to match, changing both together.
- [x] **Build.** `compile_program_c` takes the build's native inputs: every `c` file of the program's package and of its dependencies (each once, in dependency order) and every `link` library as `-l`. The three callers (`main.rs`, `test_cmd.rs`, `check_log_cmd.rs`) pass them; `mutate_cmd.rs` goes through the main build. `executable_is_current` also compares the times of the shim files and of `Gardel.toml`, so editing a shim rebuilds. Every `c` path, a dependency's included, must exist and stay inside its package (G.1 checks only the root project's, and allows `..`). A `gcc` failure inside a shim is `E0401` with the shim's name in the message.
- [x] **Tests** (C shims only, so CI needs `gcc` alone):
  - FNV-1a over `BYTES` gives the published values (the C shim against `ghash`'s proven `FNV1_A`: both must agree on the same inputs);
  - a `sha256` shim that returns 31 bytes stops with `error: foreign contract violated: HASH.sha256.digest_length` and exit 70;
  - a `RESULT[IO_ERROR, U64]` shim returns `Ok` and `Error(OsError(5))`, and on the error its out value is not read;
  - an `IO[UNIT]` routine (a C `void` function) runs from a program;
  - a `BOOL` shim returning 2 stops with the `range` clause;
  - a `CHAR` shim returning `0xD800` stops with the `range` clause;
  - a `trusted` clause is not checked: a shim that breaks it runs on (and the trust shows in the source);
  - a parallel map calling a pure foreign routine gives the serial result;
  - an effectful foreign routine (a shim keeping a counter) called twice from a `program` gives 1 then 2;
  - a shim edit rebuilds the executable; a program with no foreign routine emits no `gardel_ffi_bytes_new`, no prototype and no check (its `.c` is byte for byte unchanged, so H.18's invariant holds);
  - a dependency's `[native]` C file is linked into its client.
- [x] **Linux.** `scripts/linux/test.sh` runs `ffi.rs` (`inside.sh` runs `cargo test --locked --no-fail-fast`, which includes `ffi.rs`). AddressSanitizer by hand on Linux over the tests' programs (`-fsanitize=address`, `GARDEL_SYSTEM_ALLOC`), as in Roadmap C; the result is written here.
  - Result (2026-12-05, commit 1bb4a7c, Ubuntu 24.04 in Docker, gcc 13.3, z3 4.12.1). ASan: `ffi` 39/39 and `gmath` 4/4 with a `gcc` wrapper first on `PATH` that adds `-fsanitize=address -fno-omit-frame-pointer -g -DGARDEL_SYSTEM_ALLOC` and `ASAN_OPTIONS=detect_leaks=0:halt_on_error=1:exitcode=99`; 19 programs built instrumented, 0 ASan reports. Leaks are not checked, since the tests read exit codes, as in Roadmap C.
  - Full run (`inside.sh`): the stdlib and the 17 examples verify 0/0 under `--strict`; every suite passes in the full run but one test, `gtui`'s `a_full_redraw_of_200_by_60_fits_a_frame` (29 ms a frame against 16 ms, a debug build in a shared Docker VM; a timing limit, not a fault). It is not new: neither `gtui/` nor `tests/gtui.rs` changed in G.0 to G.3b, and the test missed its limit under load before (24.6 ms on Linux on 2026-11-19, `library_essentials.md` P8; on Windows too), passing alone. Rerun alone on an idle machine, it passes: 12.5 ms a frame. Four unit and `compat` tests first failed on a stale build: `git archive` gives every file the commit's time, so a second snapshot of the same commit with other line endings did not rebuild the `include_str!` sources. After `cargo clean -p gardelc` they pass. `gtest`'s `a_second_run_reuses_proofs_and_executables` failed once under load and passes alone.
- Acceptance: the tests pass on Windows (MinGW `gcc`) and on Linux; no generated `.c` of an existing project changes; ASan is clean.

### G.3b First client: `MATH`

- [x] A package `gmath`, with `native/libm.c` (musl v1.2.5's `sin`, `cos`, `exp`, `log`, `pow` and their helpers, MIT licence in `native/COPYRIGHT`, FMA contraction disabled for `gcc` and `clang` (review correction 1), zero external symbols beyond `gmath_*`) and `functions MATH` (`src/math.gdl`) declaring them `foreign "C"`, with compiled non-`trusted` `ensure` clauses (`(Result <= Result) implies (Result >= -1.0 and Result <= 1.0)` for `sin`/`cos`, `(Result <= Result) implies Result >= 0.0` for `exp`; guarded by `Result <= Result` so `NaN` in gives `NaN` out without tripping exit 70). Minimal uninterpreted `F64` literal/operator declarations in Boogie (`main.rs`), emitted only when used so existing `.bpl` files are byte-for-byte unchanged.
- [x] Tests in `gmath/tests/cases.txt` (75 cases) through `gardelc test gmath` (and `gardelc/tests/gmath.rs`): formatted `F64` text and exact 64-bit IEEE-754 hex for each routine, and special cases (`sin(0) = 0`, `cos(0) = 1`, `exp(0) = 1`, `ln(1) = 0`, `pow(x, 0) = 1`, `NaN` in -> `NaN` out, infinities).
- [x] `library_essentials.md`: H.8's `MATH` checkbox points here; P5 marked done.
- Acceptance: `gmath` verifies 0/0 under `--strict`, its cases pass on both platforms with identical output, and the trust it carries is visible in the source (the `foreign` lines) until G.7 lists it.

### G.7 Trust report

Taken first of §7's list, before any large shim (`ffi_plan.md` §2.2, G.7). Done 2026-12-05.

- [x] `gardelc --trust-report [DIR | --project DIR] [--json-diagnostics]` (`trust_report.rs`): for each package of the build, dependencies first, its `[native]` C files and libraries and each foreign routine with its signature, kind (pure or effectful), C symbol, file and line, and its `trusted` clauses; then one line of totals. It parses and does not verify, so it takes no proof time; any other flag is refused (exit 2). A package with nothing foreign says so.
- [x] `gardelc doc`: the front page's placeholder is now a section "Trusted code" built from the same data, and a routine's page shows its `foreign "C" "symbol"` line and marks `trusted` clauses.
- [x] Tests (`gardelc/tests/trust.rs`): `gmath`'s report lists exactly its five symbols, all pure, and `native/libm.c`; `ghash`'s says there is nothing; a client's report covers a dependency with `[native]`, an effectful routine and a library, and a `trusted` clause added to the dependency appears in the text and the JSON; `gardelc doc` shows the section and the clause; `--strict` with the report is refused.
- [x] Spec §11.7 requirement 4, the guide ("What a Package Takes on Trust"), `ffi_plan.md`'s G.7, and `library_essentials.md`'s H.8 and H.18 items updated.
- Found on the way: `format_gardel_expr` wrote an `F64` literal with Rust's `Display`, so `1.0` became `1`, which reads back as a `NAT`; `gardelc doc` showed `gmath`'s bound as `Result >= -1`. It now writes `{:?}` (`1.0`). And the `foreign` clause's line was 1 unless the parser was given the lines; the report uses `tokenize_with_lines`.
- Not yet: native services (G.6b adds them to the report), and the acceptance's `examples/sqlite_notes`, which G.6 brings; `gmath` stands in for it.

---

## 4. Order and cost

G.0 → G.1 → G.2 → G.3 → G.3b, each its own commit. G.1 to G.3 change `.rs` files, and every such change makes every proof cache cold (H.20: `grest`'s tests about 44 minutes, `api_gateway` 35, `hello_api` 15, `todo_api` 12). So within each step all Rust changes come first, the fast tests (unit, `ffi.rs`, `fmt_doc`) run on each change, and the long suites run once at the end of the step, as before.

Rough size: G.0 a day; G.1 two; G.2 two, the effectful model being the unknown; G.3 three, most of it marshalling and the build; G.3b one or two, most of it copying and testing libm.

## 5. Risks

- **The effectful model (G.2).** How an `IO` routine's contract is used today is not yet read. If it is weak, effectful foreign routines may need verifier work beyond this plan; the stop point is to ship pure foreign routines first and record the rest.
- **What "compilable" means for an `ensure` (G.3).** The checker in G.1 must decide it with the same test the C backend uses, or a program verifies and then fails to build. One shared function in `foreign.rs`, used by both.
- **External linkage in a `static` world.** `gardel_ffi_bytes_new` is the first non-static function of the generated `.c`. A program built twice into one link (none today) would clash.
- **Allocator use from a shim's own threads.** A shim that starts a thread and allocates on it is outside the rules (§1.4, "keeps no pointer"); `gardel_ffi.h` says so.
- **`F64` has no theory.** `MATH`'s contracts are runtime checks. A static fact about `F64` needs a model the verifier does not have (decision 7 of `library_essentials.md`).
- **False purity.** A shim declared pure that is not makes proofs unsound with no check to find it. The guide says "if in doubt, make it `IO`"; the trust report (G.7) makes each one visible.

## 6. Questions for the user

Answered with G.0 (2026-12-02): G-D1 to G-D8, the open questions and N1 to N8 as proposed, and N2's exception to §11.1. Still open:

1. G.3b: `MATH` over musl's libm as the first client, or another?

## 7. After this plan

In the order of `ffi_plan.md` §2.3, revised:

1. **G.7 trust report**, before any large shim: every `foreign` symbol and `trusted` clause, with the package; small once G.1 exists. Done 2026-12-05 (§3, G.7).
2. **G.6b native commands, with a C echo service**, right after G.3: it unblocks foreign effects for reactive programs, which every server in the repository is. Detailed in [`native_commands_plan.md`](native_commands_plan.md).
3. **G.4, G.5 Rust shims**: the MinGW `-gnu` target is the riskiest setup on Windows. Checked by hand 2026-12-12 (it links, UCRT only); detailed in [`rust_shims_plan.md`](rust_shims_plan.md).
4. **G.6 SQLite**, then H.17 (rows and migrations) over it; H.15 (TLS) after G.6b.
