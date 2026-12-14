programming languages
https://github.com/GardelPL/gardel

Using FFI we run into issues like different memory models.
For example EIffel have externals to get C code into Eiffel object models.

To bind C code to Elixir, you have two primary approaches: Ports (safe and isolated) or Native Implemented Functions (NIFs) (fast and direct)

Java has  Java Native Interface (JNI)

What should be the best model for Gardel?


**Yes — keep exactly these two:**

1. **Rust via C ABI** (high-performance path)  
2. **Ports-style isolation** (safe/default path)

### Why only these two

They cover the essential spectrum cleanly without diluting the design:

- **Rust C ABI** gives you the fast, zero-copy (or minimal-copy) route that matches Gardel’s existing C11 backend and the fact that `gardelc` is already written in Rust. It is the pragmatic choice for pure computational kernels and systems libraries.
- **Ports-style isolation** (message-passing / separate process) gives you the strongest guarantee that foreign code cannot break Gardel’s purity, totality, determinism, linear IO firewall, or memory model. It is the safe default for everything else.

Everything else (raw C, NIFs, JNI, unrestricted FFI, etc.) can be reduced to one of these two or simply omitted. Supporting more options would add complexity to the language, the verifier, the runtime, and the mental model without proportional benefit.

### Concrete language-level consequence

Define a single foreign declaration form that can be realized in either of the two modes:

- `foreign ...` with an implementation attribute or pragma that selects `c_abi` or `port`.
- The same `require` / `ensure` contracts apply in both cases.
- The verifier treats both as uninterpreted functions bounded only by those contracts.

This keeps the surface area minimal while still giving developers the two tools they actually need.

**Recommendation**: Officially support only  
**Rust-style C ABI** + **Ports-style isolation**.

Here are concrete draft examples showing how both interop styles could look in Gardel.  
I kept the syntax consistent with Gardel’s existing style (modules, `require`/`ensure`, linear `IO`, pure functions, etc.).

### 1. High-performance path — Rust via C ABI

**Use case**: Call a pure, high-performance Rust function that computes a cryptographic hash or a numerical kernel.

```eiffel
-- File: crypto_ffi.gdl
module CRYPTO_FFI

feature {ANY}

  -- Thin foreign declaration. The implementation lives in a Rust cdylib.
  sha256(data: BYTES): BYTES
    require
      not_empty: data.count > 0
      reasonable_size: data.count <= 1_048_576   -- 1 MiB limit
    foreign "C" "librust_crypto" "rust_sha256"
    ensure
      result_length: Result.count = 32
      deterministic: True   -- pure function, same input → same output
    end

  -- Convenience wrapper that stays fully verified on the Gardel side
  hash_file(path: STRING): RESULT[IO_ERROR, BYTES]
    do
      with IO
        content <- read_file(path)
        match content
        case Ok(bytes) then
          Ok(sha256(bytes))
        case Err(e) then
          Err(e)
        end
      end
    end

end
```

Corresponding Rust side (sketch):

```rust
// Rust crate compiled as cdylib
#[no_mangle]
pub extern "C" fn rust_sha256(
    data_ptr: *const u8,
    data_len: usize,
    out_ptr: *mut u8,          // caller-provided 32-byte buffer
) -> i32 {
    // ... pure computation, no panic across boundary ...
    0 // success
}
```

### 2. Safe path — Ports-style isolation

**Use case**: Talk to a large, effectful, or untrusted service (e.g. a legacy Python ML model, a database proxy, or an external process) without risking Gardel’s purity or memory model.

```eiffel
-- File: ml_port.gdl
module ML_PORT

feature {ANY}

  -- Foreign declaration that is realized as a Port (separate process)
  predict(features: SEQ[F64]): RESULT[PORT_ERROR, SEQ[F64]]
    require
      valid_features: features.count = 128
      all_finite: features.all(agent (x) do x.is_finite end)
    foreign "port" "ml_worker" "predict"
    -- The runtime starts/manages a long-lived worker process.
    -- Data is serialized, sent, and the answer is deserialized.
    ensure
      same_length: Result.is_ok implies Result.ok.count = 10
    end

  -- Higher-level verified API
  classify(image: BYTES): RESULT[IO_ERROR, NAT]
    require
      image_ok: image.count > 0
    do
      with IO
        feats <- extract_features(image)          -- pure Gardel code
        match predict(feats)
        case Ok(scores) then
          Ok(argmax(scores))
        case Err(e) then
          Err(map_port_error(e))
        end
      end
    end

end
```

Runtime behaviour (conceptual):

- The first call to `predict` starts a worker process (the “port”).
- Arguments are serialized (e.g. via the existing `gjson` / `BYTES` machinery).
- The worker runs in complete isolation; a crash only produces a `PORT_ERROR`.
- The worker can be written in any language (Python, Elixir, Rust, C…).

### Side-by-side comparison in a single client module

```eiffel
module EXAMPLE

feature {ANY}

  demo
    do
      with IO
        -- Fast path (Rust C ABI)
        let h = CRYPTO_FFI.sha256(some_bytes)

        -- Safe path (Port)
        let prediction = ML_PORT.predict(feature_vector)

        print(h)
        print(prediction)
      end
    end

end
```

### Key design points illustrated

- Both styles use the **same surface syntax** (`foreign "C" …` vs `foreign "port" …`).
- Contracts (`require`/`ensure`) are written in Gardel and become the only facts the verifier is allowed to use.
- Pure computational work prefers the C-ABI/Rust route.
- Anything effectful, large, or untrusted prefers the Port route.
- Linear `IO` still protects the rest of the program.

Would you like me to expand any of these examples (error handling, resource lifetime, serialization format, or the exact foreign declaration grammar)?

**Yes.**

For both SQLite and PostgreSQL the practical starting point is the **C ABI** path (option 1).

### Why C ABI first

- **SQLite** ships as a C library (`sqlite3.h` / `libsqlite3`). Almost every language binding ultimately calls this C API.
- **PostgreSQL** client access goes through **libpq** (the official C library). Higher-level drivers are almost always thin wrappers around it.

Because Gardel already lowers to C11 and we chose “Rust via C ABI” as the high-performance interop route, the natural order is:

1. Expose a thin, contract-bearing C-ABI interface in Gardel (`foreign "C" ...`).
2. Implement that interface either:
   - by linking directly against `libsqlite3` / `libpq`, or
   - (often better) by going through a well-maintained Rust crate (`rusqlite`, `tokio-postgres` / `postgres`, etc.) that already has safe Rust bindings and then re-exports a clean C ABI with `cbindgen`.

### Sketch for SQLite (C ABI route)

```eiffel
module SQLITE

feature {ANY}

  open(path: STRING): RESULT[SQLITE_ERROR, DB_HANDLE]
    require
      path_not_empty: path.count > 0
    foreign "C" "gardel_sqlite" "sqlite_open"
    ensure
      -- handle is opaque and only usable through this module
    end

  exec(db: DB_HANDLE; sql: STRING): RESULT[SQLITE_ERROR, UNIT]
    require
      valid_handle: db.is_open
      sql_not_empty: sql.count > 0
    foreign "C" "gardel_sqlite" "sqlite_exec"
    end

  -- higher-level verified helpers written in pure Gardel
  ...
end
```

The Rust (or pure C) side would provide the `gardel_sqlite` shared library that talks to the real SQLite C API and respects the contracts.

### When you might still use the Port style

- You want complete isolation (e.g. a multi-tenant system where a malicious SQL query must not be able to crash the Gardel process).
- You prefer to talk to a separate database proxy process.
- You are prototyping and don’t want to deal with linking yet.

In that case you would write:

```eiffel
foreign "port" "sqlite_worker" "exec"
```

…and let a worker process own the real SQLite/Postgres connection.

### Bottom line

- For production SQLite or Postgres support → start with the **C ABI** route (directly or via a Rust crate that exposes C ABI).
- Keep the Port style available as the isolation alternative.
- Both still carry Gardel-side `require`/`ensure` contracts so the verifier stays useful.

So yes: C ABI is the foundation you need first for native database drivers.