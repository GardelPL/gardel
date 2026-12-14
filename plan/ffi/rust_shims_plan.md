# Phase G.4 and G.5: Rust Shims, Detailed Plan

**Status:** Decisions R1 to R8 approved by the user (2026-12-12), with R3 corrected the same day (§2, note under the table). The toolchain checks of §1 are done.

**Scope.** G.4 and G.5 of [`ffi_plan.md`](ffi_plan.md): `rust = [...]` in `[native]`, building and linking Rust shims on Windows (MinGW `gcc`) and Linux, the `gardel-ffi` crate, `gardelc ffi-bindings`, and `examples/ffi_hash`. G.6 (SQLite over `rusqlite`) comes after and is not planned here.

---

## 1. What exists today

Read from the code and checked by hand on 2026-12-12:

| Area | Today | What G.4 and G.5 touch |
| :--- | :--- | :--- |
| Manifest | `manifest.rs`: `NativeSection { c, link, services }`; `collect_native_inputs` gives `NativeBuildInputs { c_files, link_libs, include_dirs, manifests, services }`, dependencies first. | A `rust` list of crate directories, validated like `c`, carried into `NativeBuildInputs`. |
| C build | `main.rs`: `compile_program_c` runs `gcc -O3 -fopenmp`, `-include build/gardel_ffi.h`, the program's `.c`, each shim `.c`, then `-l` libraries and `GCC_NET_LIBS`. `executable_is_current` compares the executable's time with the `.c`, shim `.c` and `.h`, `Gardel.toml` and `gardel_ffi.h` files. | Run Cargo before `gcc`, add the static library and Rust's system libraries to the link, and make the library's time part of `executable_is_current`. |
| FFI contract | G.3: a shim allocates `BYTES` with `gardel_ffi_bytes_new`; `gardel_ffi.h` holds the prototypes `gcc` checks (E0401). G.6b: services have the fixed signature `int32_t sym(const uint8_t*, size_t, gardel_bytes*)`. | The same contract from Rust: G.5's crate wraps it, and the generated `.rs` bindings make `cargo build` check signatures as `gardel_ffi.h` makes `gcc` check them. |
| Trust report | G.7: C files, libraries, foreign routines, `trusted` clauses, services. | Rust crates, and the crates they depend on (from `Cargo.lock`), are trusted code too. |
| Toolchain, Windows | `rustup`: `stable-x86_64-pc-windows-msvc` default; `x86_64-pc-windows-gnu` added 2026-12-12. MinGW-w64 `gcc` 13.2, UCRT. | — |
| Toolchain, Linux | `gardel-linux` image: `rustc` 1.100, `gcc` 13.3; crates.io reachable over HTTPS from the container (port 80 is not needed). | — |

**Checked by hand (2026-12-12, `scratchpad/rustlink`):**

- A Rust `staticlib` built with `--target x86_64-pc-windows-gnu`, using `std` (heap, `format!`, a thread, `catch_unwind`), links into a C program with MinGW `gcc` 13.2 and runs: FNV-1a of `hello` is `a430d84680aabd0b`. The executable imports only UCRT (`api-ms-win-crt-*`), no `msvcrt.dll`: no two C runtimes in one process. Rust's system libraries: `kernel32 ntdll userenv ws2_32 dbghelp`.
- The same on Linux: `gcc_s util rt pthread m dl c`; clean under ASan with leak checking on.
- Two Rust static libraries in one program link and run, but only because the linker takes `std` from the first archive and ignores the second's copy. That holds while both come from the same compiler with the same settings, which `gardelc` cannot promise across packages. Hence R2.

---

## 2. Decisions (approved 2026-12-12)

| # | Question | Proposed decision |
| :--- | :--- | :--- |
| R1 | **Manifest syntax** | `rust = ["native/hash"]` in `[native]`, as in `ffi_plan.md`: each entry a crate directory, relative to the package, holding a `Cargo.toml`. Checked like `c` (exists, inside the package, no duplicates). |
| R2 | **One Rust library per build** | `gardelc` writes one crate, `build/rust/Cargo.toml`, depending on every package's shim crate by path, with `crate-type = ["staticlib"]` and a `lib.rs` of `pub use <crate>;` lines so each crate's `#[no_mangle]` symbols are kept. One `std`, one set of Rust settings, one archive to link. Each shim crate is an `rlib` (the default), so it builds alone too. *Alternative:* one `staticlib` per crate, which works only by archive order (§1). |
| R3 | **Profile and panics** | The generated crate is the top of the build, so its `[profile.release]` is the one Cargo uses: `panic = "unwind"` (Cargo's default), `opt-level = 3`, `debug = false`. A panic never crosses into C: G.5's `guard` catches it and returns a status; a panic that reaches an `extern "C"` boundary aborts (Rust's own rule since 1.81), which is the backstop. |
| R4 | **Target and missing tools** | Windows: `--target x86_64-pc-windows-gnu`, always passed by `gardelc`. Linux: the host target. No `cargo`, or no GNU target on Windows: the build stops with an error that gives the command to run (`rustup target add x86_64-pc-windows-gnu`). Tests that need Cargo skip with a message when it is absent. |
| R5 | **Rebuilds** | Cargo decides: `gardelc` runs `cargo build --release` on every build of a project with Rust shims (a no-op takes well under a second), with `CARGO_TARGET_DIR=build/rust/target`. The executable is rebuilt when the archive is newer than it. |
| R6 | **Network and crates** | `--locked`, with the generated `build/rust/Cargo.lock` kept beside the build. Crates come from crates.io at the first build (reachable on both platforms). No vendoring now; `gardelc` passes `--offline` when `GARDEL_OFFLINE=1`, for CI with a warm Cargo cache. Vendoring can be added later without changing manifests. |
| R7 | **`gardel-ffi` crate and bindings** | `tools/gardel-ffi`, no dependencies, used by shims as a path dependency. `gardelc ffi-bindings <module>` writes `gardel_<module>.rs` beside the crate (`src/`), with the `extern "C"` declarations the shim must match and `const _: unsafe extern "C" fn(...) -> ... = sym;` checks. |
| R8 | **Trust report** | Each package's Rust crates, and the number and names of the crates in the generated `Cargo.lock`, are listed with the C files: they are trusted code like any shim. |

**R3 corrected (2026-12-12).** As approved, R3 set `panic = "abort"` and had `guard` catch panics. The two exclude each other: with `abort` nothing unwinds, so `catch_unwind` in `guard` never catches and every panic aborts. Checked by hand with the MinGW link: with `unwind`, a guarded routine that panics returns its status (99 in the test), and an unguarded one ends the process with "non-unwinding panic. aborting." at the boundary, before C. So the profile keeps `unwind`; what R3 asked for (no panic into C, abort as the backstop) holds. A caught panic still prints Rust's panic message on standard error; `guard` leaves the default hook in place, so the message helps find the bug.

---

## 3. Steps

Each step ends with the fast suites green, `gardelc --stdlib --strict` 0/0 and `cargo clippy` with no new warnings; the full suite runs once at the end, then Linux with ASan.

### Step 1: Specification and guide
- [x] Spec §11.7: `rust` in `[native]`, the one-library rule (R2), the panic rule (R3), the target (R4), Cargo and `GARDEL_OFFLINE` (R5, R6), bindings (R7), and Rust crates in the trust report (R8); §2's `[native]` line; shim obligation 5.
- [x] Guide, "Calling C": "A Shim in Rust", with `gardel-ffi` and `gardelc ffi-bindings`.

### Step 2: G.4, Rust shims in the build
- [x] `manifest.rs`: `rust: Vec<(String, usize)>` in `NativeSection`, checked as in R1; `rust_crates` in `NativeBuildInputs`, dependencies first.
- [x] `rust_build.rs` (new, in `VERIFIER_SOURCES` in sorted order): write `build/rust/` (R2, R3), run Cargo (R4, R5, R6), read `--print native-static-libs` once per build and cache it beside the archive, return the archive and the libraries. rustc prints the list only when it builds the library, so it comes through `CARGO_ENCODED_RUSTFLAGS=--print=native-static-libs` and is kept in `build/rust/native-static-libs.txt`. A failure is `E0402: rust_build_failed`. R6 in practice: `--locked` needs a `Cargo.lock`, so the first build, and one whose set of crates changed, resolve without it; every other build is `--locked`.
- [x] `compile_program_c` and `executable_is_current`: the archive after the shim `.c` files, Rust's libraries after the `-l` libraries; the same in `gardelc test` and `gardelc check-log`.
- [x] Tests (`tests/rust_shims.rs`, skipped without Cargo; and two unit tests, `manifest` and `rust_build`): an FNV-1a crate with no dependencies gives the same values as G.3's C shim; two packages with a crate each link into one program (one `std`); a panicking shim behind `guard` gives `Error(OsError(...))`, and without `guard` aborts with the panic exit; a Rust service (G.6b) answers `NativeReply`; editing the crate rebuilds; a missing GNU target gives the `rustup` message (by pointing `gardelc` at a target that is not installed).

### Step 3: G.5, `gardel-ffi` and bindings
- [x] `tools/gardel-ffi`: `BytesIn<'a>`, `BytesOut` (through `gardel_ffi_bytes_new`), `Status`, `guard` (a panic gives `PANICKED`, 70). Un-ignored in `.gitignore` (`tools/*` was ignored). It has no test binary of its own: `gardel_ffi_bytes_new` is defined only by a Gardel program, so the crate is tested through `tests/rust_shims.rs`.
- [x] `gardelc ffi-bindings <MODULE> [--project DIR] [--out FILE]` (R7), in `rust_build.rs`. Beyond the plan: every build rewrites each bindings file it finds in a shim crate's `src/` (by its first line), so the check follows the `.gdl` without the command being run again; without that, G.5's acceptance would hold only for someone who reran it. Native services have no bindings yet: their signature is fixed, and `gardel_ffi.h` checks a C service.
- [x] `examples/ffi_hash`: the `HASH` module of `ffi_plan.md` (G-D2) over the `sha2` crate; verifies 0/0 under `--strict`. It hashes a line of standard input, not a file: a `program` has no file reading (files are a reactive program's commands).
- [x] Tests: changing a parameter type in the `.gdl` without updating the shim fails `cargo build` with a type error ("mismatched types", through `E0402`); `guard` gives `Error(OsError(70))` and `BytesOut` a result; `ffi_hash` gives the SHA-256 of `abc` and of the empty line.

### Step 4: Trust report
- [x] R8 in `trust_report.rs`, text, JSON and `gardelc doc`; `tests/trust.rs`. Each package's crates (directory and crate name); the crates.io crates of the last build's `build/rust/Cargo.lock` with versions, or "not resolved yet" before a build; the totals line counts Rust crates only when there are some, so a C-only build's line is unchanged. For `ffi_hash`: 10 crates, `sha2 0.10.9` among them.

### Step 5: Windows full suite, then Linux and ASan
- [x] The full suite on Windows, on 44d3aa0 (2026-12-12): 259 unit tests and every suite pass; the gtui timing test alone gives 8.8 ms a frame; `--stdlib --strict` 0/0.
- [x] Linux in Docker: `rust_shims`, `ffi`, `native_commands` and `trust` under ASan (the C side is instrumented; Rust code is not, which is noted), then the full suite. On 44d3aa0 (2026-12-12), Ubuntu 24.04, gcc 13.3, rustc 1.100: ASan over `rust_shims`, `native_commands`, `trust`, `ffi` and `gmath`, 34 instrumented gcc calls, 7 of them links with the Rust archive, 0 reports. Full run: the stdlib and 18 examples 0/0 (`ffi_hash` fetches `sha2` from crates.io in the container), 260 unit tests, every suite passes but the gtui timing test (29.6 ms under the full run's load); alone it passes at 14.9 ms, as in the G.3b and G.6b runs. The `unreachable-pub` warnings in that log are gtoml's `#[path]` copy of `manifest.rs` and name items older than this change.

---

## 4. Costs and risks

- **Cold proof caches.** A new `.rs` file and edits to `main.rs` make every cache cold once, as in G.1 to G.6b.
- **First build time.** A crate with dependencies (`sha2`) takes tens of seconds to build the first time; tests that build Rust share one `CARGO_TARGET_DIR` where they can.
- **Two compilers' rules.** The C side keeps `gardel_ffi_bytes_new` as the only allocator for `BYTES` crossing to Gardel; a shim never returns memory from Rust's allocator. `guard` and `BytesOut` make that the easy path.
- **ASan sees only C.** Rust code is not instrumented; a Rust bug that corrupts memory shows only where C touches it. Miri or Rust's own sanitizers are out of scope.
