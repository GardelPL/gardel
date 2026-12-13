# Gardel SQLite (`gsqlite`)

SQLite for Gardel programs (Phase G, task G.6), through a Rust shim over [`rusqlite`](https://crates.io/crates/rusqlite) with SQLite built in, so no system library is needed on any platform.

```toml
[dependencies]
gsqlite = { path = "../gsqlite" }
gjson = { path = "../gjson" }
```

The first build compiles SQLite's C with Cargo, which takes about two minutes; later builds reuse it.

## The modules

`DB` is an open database: a **foreign handle** (spec §11.7, Handles), released by the runtime when the last reference goes, or at the end of the program for one still alive. A program keeps one like any value but cannot make one or compare two.

`SQLITE` holds the effectful routines, each a call into the shim:

| Routine | C symbol | Gives |
| :--- | :--- | :--- |
| `open(path: STRING): IO[RESULT[IO_ERROR, DB]]` | `gsqlite_open` | the database in `path` (made if missing; `":memory:"` for one in memory) |
| `exec(db: DB, sql: STRING, params: BYTES): IO[RESULT[IO_ERROR, NAT]]` | `gsqlite_exec` | how many rows one statement changed |
| `query(db: DB, sql: STRING, params: BYTES): IO[RESULT[IO_ERROR, BYTES]]` | `gsqlite_query` | one statement's rows, read with `SQL.rows` |
| `message(db: DB): IO[BYTES]` | `gsqlite_message` | the text of the last error, read with `SQL.text` |
| `close(db: DB): IO[UNIT]` | `gsqlite_close` | closes the database now; again does nothing |

`DB`'s release symbol is `gsqlite_release`.

`SQL_VALUE` is a value in a column or a parameter: `SqlNull`, `SqlInt(I64)`, `SqlReal(STRING)` (decimal text, as SQLite writes it, since Gardel has no `F64` parser yet), `SqlText(STRING)`, `SqlBlob(BYTES)`.

`SQL` is pure Gardel, verified: `params(LIST[SQL_VALUE]): BYTES` writes the parameters, bound to `?1`, `?2`, ... and never spliced into the SQL; `rows(BYTES)` reads the rows back as `LIST[LIST[SQL_VALUE]]`.

```eiffel
added <- SQLITE.query(db, "insert into notes (text) values (?1) returning id",
                      SQL.params(LIST.empty.prepend(SqlText(t))))
```

## Errors

A failure is `Error(OsError(code))`:

| Code | Meaning |
| :--- | :--- |
| 1 to 28 | SQLite's primary result code: 1 an error in the SQL, 14 a file that cannot be opened, 19 a broken constraint, 26 a file that is not a database, ... |
| 70 | the shim panicked, or `SQL.rows` was given bytes not in the row format (a shim bug) |
| 71 | the database was closed with `close` |

## The row format

Parameters and rows cross as JSON, each value tagged with its storage class so no type is guessed: `null`, `{"i":"42"}`, `{"r":"1.5"}`, `{"t":"text"}`, `{"b":"68656c"}` (hexadecimal). Integers and reals travel as text, so no precision is lost in JSON numbers. Parameters are an array of values, rows an array of arrays. G.6b's SQLite service uses the same format.

## What is trusted

`gardelc --trust-report` lists the five `SQLITE` routines, `DB`'s release symbol, the crate `native/sqlite`, and after a build the crates it depends on (`rusqlite`, `libsqlite3-sys`, which carries SQLite's C, and `serde_json`). `SQL` and `SQL_VALUE` are verified Gardel.

`examples/sqlite_notes` uses the library.
