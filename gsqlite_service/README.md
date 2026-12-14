# Gardel SQLite service (`gsqlite_service`)

SQLite for **reactive programs** (Phase G, task G.6b). A reactive program has no `IO`, so it cannot call `gsqlite`'s routines; it sends `Native` commands to the native service `sqlite` instead, and each is answered by one `NativeReply` event (spec §11.6). The service runs on a helper thread of its own, one request at a time in the order sent, so a slow query never holds up timers, sockets or a `Shutdown`. It is the same Rust code as `gsqlite`, over [`rusqlite`](https://crates.io/crates/rusqlite) with SQLite built in, and the same row format.

```toml
[dependencies]
gsqlite-service = { path = "../gsqlite_service" }
gsqlite = { path = "../gsqlite" }
```

The package declares the service in its own `Gardel.toml` (`[native.services] sqlite = "gsqlite_service"`), so a client declares nothing. The first build compiles SQLite's C with Cargo, which takes about two minutes; later builds reuse it.

## The modules

`SQLITE_SERVICE` builds the commands, each under a tag `t` that its reply carries back:

| Routine | Reply read with | Gives |
| :--- | :--- | :--- |
| `open(t, path: STRING): COMMAND` | `SQLITE_REPLY.opened` | the number of the database in `path` (made if missing; `":memory:"` for one in memory) |
| `exec(t, db: NAT, sql: STRING, ps: LIST[SQL_VALUE]): COMMAND` | `SQLITE_REPLY.changed` | how many rows one statement changed |
| `query(t, db, sql, ps): COMMAND` | `SQLITE_REPLY.rows` | one statement's rows, `LIST[LIST[SQL_VALUE]]` |
| `batch(t, db, steps: LIST[SQL_STEP]): COMMAND` | `SQLITE_REPLY.changes` | runs every step in one transaction, all or none, and gives what each changed |
| `close(t, db): COMMAND` | `res.is_ok` | closes the database; again does nothing |

`SQL_STEP.make(sql, ps)` is one statement of a batch. Parameters (`SQL_VALUE`, from `gsqlite`) are bound to `?1`, `?2`, ..., never spliced into the SQL. A database is a number, not a handle: nothing but bytes crosses to a service, and numbers are never given twice.

```eiffel
-- in init or step: ask
Continue(s, LIST.empty.prepend(SQLITE_SERVICE.query(3, db, "select id, title from todos order by id", LIST.empty)))

-- in step: the answer
case NativeReply(t, res) then
  if t = 3 then
    match SQLITE_REPLY.rows(res)
      case Ok(rows) then ...
      case Error(e) then ...
    end
  else ... end
```

`SQLITE_REPLY`'s routines are pure, verified gateways: a reply is untrusted bytes until one of them reads it.

## Errors

A failure is `Error(OsError(code))`:

| Code | Meaning |
| :--- | :--- |
| 1 to 28 | SQLite's primary result code: 1 an error in the SQL, 14 a file that cannot be opened, 19 a broken constraint, 26 a file that is not a database, ... |
| 2 | the build has no service `sqlite` (from the host) |
| 21 | a request not in the format, or a database number never given |
| 70 | the service panicked, or a reply not in the format (a service bug) |
| 71 | the database was closed |
| 125 | the request was sent while the program stopped (from the host) |

SQLite's error text is not passed back; only the code is.

## Replay

The host logs each request and its reply. A replay (`GARDEL_REPLAY`) or a scripted run (`GARDEL_EVENTS`, with `NativeReply:<tag>:<text>` and `NativeFailed:<tag>:<code>`) reads the replies from the log or the script and calls no service, so a recorded session replays exactly with no database at all.

## What is trusted

`gardelc --trust-report` lists the service `sqlite` and its symbol `gsqlite_service`, the crate `native/service`, and `gsqlite`'s crate and routines, which the service's crate uses and which are linked in, with the crates they depend on. `SQLITE_SERVICE`, `SQLITE_REPLY` and `SQL_STEP` are verified Gardel.

`gsqlite_service/tests` holds the program `gardelc/tests/sqlite_service.rs` runs, which sends every request once.
