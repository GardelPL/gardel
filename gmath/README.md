# Gardel math (`gmath`)

IEEE-754 binary64 elementary functions (Phase G, task G.3b; Phase H, task H.8), backed by one bundled C implementation so every platform computes the same bits.

```toml
[dependencies]
gmath = { path = "../gmath" }
```

## The module

`MATH` is a `functions` module declaring five pure `foreign "C"` routines:

| Routine | C symbol | Contract (checked at run time) |
| :--- | :--- | :--- |
| `sin(x: F64): F64` | `gmath_sin` | `(Result <= Result) implies (Result >= -1.0 and Result <= 1.0)` |
| `cos(x: F64): F64` | `gmath_cos` | `(Result <= Result) implies (Result >= -1.0 and Result <= 1.0)` |
| `exp(x: F64): F64` | `gmath_exp` | `(Result <= Result) implies Result >= 0.0` |
| `ln(x: F64): F64` | `gmath_log` | none |
| `pow(x: F64, y: F64): F64` | `gmath_pow` | none |

The C implementation in `native/libm.c` is extracted from musl libc v1.2.5 (MIT license; see `native/COPYRIGHT`) with internal helpers marked `static`, public entry points prefixed `gmath_`, and FMA contraction disabled for `gcc` and `clang` (a fused multiply-add rounds once where the code expects two roundings), so results are bit-for-bit identical on every target, with or without FMA hardware, without linking the host `libm`.

## What is trusted and what is checked

- **Foreign code.** Each routine's implementation is C code the verifier cannot see; the trust it carries is visible directly in the `foreign "C"` declarations in `src/math.gdl` (and will be listed by the trust report in G.7).
- **Contracts.** None of the `ensure` clauses is `trusted`: each is compiled to a C runtime check on every call (exit 70 on violation). Because `F64` has no arithmetic theory in the verifier yet, these contracts are runtime checks and prove little statically.
- **Not in `gmath`.** `sqrt`, `floor`, `ceil`, `round`, `abs`, `min`, and `max` are exactly defined by IEEE-754 and need no foreign C library; they belong to H.8.

## Tests

`gardelc test gmath` verifies `gmath` and `gmath/tests` and runs every case in `tests/cases.txt`:

- representative inputs for `sin`, `cos`, `exp`, `ln`, and `pow` (negative, zero, small, unit, irrational, large, and subnormal/overflow edges), checking both the formatted `F64` text and exact IEEE-754 64-bit hex representation;
- special cases: `sin(0) = 0`, `cos(0) = 1`, `exp(0) = 1`, `ln(1) = 0`, `pow(x, 0) = 1` (including `pow(NaN, 0) = 1`), `NaN` in -> `NaN` out, and infinities.

`gardelc/tests/gmath.rs` runs `gardelc test gmath` and checks `gmath` under `--strict`.
