# Gardel traces (`gtrace`)

Properties of recorded runs (Task H.20). A reactive program run with `GARDEL_RECORD=<file>` writes an event log (spec §11.6): its arguments, every event it got and every command it gave, in order. `gtrace` reads such a log into a list of entries, and a property is a pure routine over that list:

```eiffel
holds(log: LIST[LOG_ENTRY]): BOOL
```

`gardelc check-log <LOG> <MODULE.routine> [--project <DIR>]` runs one over a log: it holds (exit status 0), it does not (1), or the log is not a log (2). The property is a routine of the package in `DIR`, which is `gtrace` or depends on it.

```toml
[dependencies]
gtrace = { path = "../gtrace" }
```

**This proves nothing about runs that were not recorded.** It is a test: what the verifier cannot prove of every run, such as what a server sends, is checked of the runs a test records. Decision 12 of Phase H: the property language is Gardel, so no new language is needed.

## The types

| Type | What it is |
| :--- | :--- |
| `LOG_ENTRY` | One line of a log: `LogHeader(program)`, `LogArg(text)`, `LogEvent(name, fields)`, `LogCommand(name, fields)` or `LogExit(code)`. Fields are bytes, with their `%XX` escapes read: `event Received:1:hi` is `LogEvent("Received", ["1", "hi"])`. `field(i)`, `number(i)`, `connection` (the one a socket entry names), `event_on(n, c)` and `command_on(n, c)` read them. |
| `LOG_READER` | `read(lines)`: the entries of the lines of a log, or a `LOG_ERROR`, `NotALog` when the first line is not a `gardel-log 1` header, or `BadLine(n)`. |
| `TRACE` | Properties of any program with sockets, and the pieces to write others with. |

Entries stay names and bytes, not `EVENT` and `COMMAND` values: only the host can make a `CONN_ID`, so a connection is the number the log gives it.

## Properties

| Property | Holds when |
| :--- | :--- |
| `TRACE.no_send_after_close(log)` | No `Send` on a connection comes after the program's `Close` of it or after its `Closed`. |
| `TRACE.every_request_answered(log)` | Each `Received` on a connection is followed by a `Send` on it before its `Closed`. A request here is what one read brings; a protocol whose messages span reads, as HTTP's do, has a property of its own. |
| `TRACE.answered_within(log, n)` | Each `Received` on a connection is followed by a `Send` on it within the next `n` entries. |

The pieces: `connections(log)`, the connections accepted or made, in order; `received(log, c)` and `sent(log, c)`, the bytes received and sent on `c`, joined; `closed_after_sends(log, c)`, whether the program closed `c` and sent nothing after; `sends_none(log, c)`.

`grest`'s `REST_TRACE` uses them for HTTP: `each_request_answered`, that each complete request on a connection gets an answer, in order, and `closes_when_asked`, that a request asking to close, an HTTP/1.0 one, and bytes that are not a request are answered last and the connection closed. Each reads the bytes of a connection with `ghttp`'s parsers, so neither depends on where TCP cut them.

## Tests

`gardelc/tests/gtrace.rs` runs properties over a log written by hand: they hold or fail as the log says, a log with no header or a bad escape is refused with its line, and so is a package that does not depend on `gtrace`. `gardelc/tests/packages.rs` records `hello_api`'s socket session, with split, pipelined, `HEAD`, chunked, HTTP/1.0 and idle connections, and runs `REST_TRACE`'s two properties and `no_send_after_close` over it; each of `REST_TRACE`'s fails over the log with an answer taken out or with no `Close`. `gardelc/tests/todo_api.rs` runs them over `todo_api`'s recording.

Nothing here is proven beyond termination and the absence of overflow: a property is a test.
