# json_check

[`gjson`](../../gjson/README.md)'s validator and canonical writer as a C library (Task G.9). Two routines of a `functions` module are marked `export "C"`, and `gardelc` builds a shared library, a static library and a header from them. Any language that calls C can then use the verified parser.

```gardel
canonical(b: BYTES): BYTES
  export "C" "json_check_canonical"
  require
    small: b.length <= 4194304
  do
    ...
  end
```

## Build

From the repository root (`gardelc` builds into `build` under the directory it runs in):

```
$ gardelc --project examples/json_check
...
      Built C libraries                       -> build/json_check.dll, build/libjson_check.a, build/json_check.h
```

On Linux the shared library is `build/libjson_check.so`.

## The C side

`build/json_check.h` declares:

```c
typedef struct json_check_bytes { uint8_t *data; size_t len; } json_check_bytes;
const char *json_check_failure(void);
void json_check_free(uint8_t *data);

int32_t json_check_valid(const uint8_t *b, size_t b_len, uint8_t *out);
int32_t json_check_canonical(const uint8_t *b, size_t b_len, json_check_bytes *out);
```

Each function returns a status and writes its result through `out` only on 0:

| Status | Meaning |
| :--- | :--- |
| `0` | The result is written |
| `1` | A `require` clause is false, so the routine did not run. `json_check_failure()` names it: `"JSON_CHECK.canonical.small"` for an input over 4 MiB |
| `2` | An argument is out of range: a NULL pointer with a length, or `out` NULL |

A `BYTES` argument is copied on entry, so the caller's buffer is its own again when the call returns. The result of `canonical` is new memory, freed with `json_check_free`, never with the caller's own `free`. It is empty when the input is not JSON, which no JSON text is. Any thread may call at any time.

## The callers

`caller.c` reads JSON on its standard input and prints it canonically; with `--self-test` it checks each status and calls from 8 threads at once. On Windows, from `examples/json_check` after the build above:

```
$ gcc -I../../build caller.c ../../build/json_check.dll -o ../../build/caller
$ printf '{"x": [1, 2], "a": "b"}' | ../../build/caller
{"a":"b","x":[1,2]}
```

The program needs `json_check.dll` beside it or on the `PATH`. On Linux, link with `-L../../build -ljson_check` and run with `LD_LIBRARY_PATH=../../build`. For the static library, link `../../build/libjson_check.a` in place of the shared one.

`caller.py` loads the shared library through `ctypes`:

```
$ python3 caller.py ../../build/libjson_check.so
ok
```

From MSVC, use the DLL: MinGW's static library is not reliably linked by `link.exe`.
