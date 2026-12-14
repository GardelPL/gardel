# Gardel ports (`gport`)

Worker processes for **reactive programs** (Phase G, task G.8). A worker is any program, in any language, that reads requests on its standard input and writes replies on its standard output, one JSON value a line. The program starts it with `RunProcess` and speaks to it with `WriteProcess` and `ProcessOutput` (spec §11.6); `gport` adds the protocol: ids, lines, and a gateway for what the worker writes, which is untrusted input. Nothing here is foreign code: the worker is a separate process, and the trust report is unchanged.

```toml
[dependencies]
gport = { path = "../gport" }
gjson = { path = "../gjson" }
```

## The protocol

A request is one line, `{"body":<json>,"id":n}`; a reply is one line, `{"id":n,"ok":<json>}` or `{"id":n,"error":"<text>"}`. Keys may come in any order, and replies too. Ids start at 1 and wrap at 1e9. A `\r` before the line break is dropped, so a Python worker on Windows, whose text mode writes `\r\n`, needs no care. A worker must flush each reply (`python -u`, or `flush=True`), or it sits in the worker's buffer.

```python
import json, sys

for line in sys.stdin:
    req = json.loads(line)
    print(json.dumps({"id": req["id"], "ok": req["body"]}), flush=True)
```

## The modules

`PORT` is a value the program keeps in its state: the worker, the unfinished line, the ids that wait (at most 64), the next id, and why the port broke, once it has. `PORTS` works on it:

| Routine | Gives |
| :--- | :--- |
| `PORT.make` (`PORT.limited(n)`) | a port with no worker; a line from it may hold 1 MiB (`n` bytes, at most 4 MiB) |
| `PORTS.run(tag, program, args, dir)` | the `RunProcess` that starts the worker; on `ProcessStarted(tag, p)`, keep `p.started(proc)` |
| `PORTS.ask(p, body)` | `Asked(port, id, command)`: the port with `id` waiting, and the `WriteProcess` to return; or `Unsendable(err)`: `Closed` (no worker, or broken), `Busy` (64 wait), `TooLong` or `Malformed` (not one line under 1 MiB) |
| `PORTS.output(p, data)` | on `ProcessOutput(proc, data)` when `p.owns(proc)`: a `PORT_OUTPUT`, the port after it and the `PORT_REPLY`s it completes, oldest first |
| `PORTS.exited(p, code)` | on `ProcessExited`: every request that waits fails with `Exited(code)`, and the port has no worker |

A `PORT_REPLY` is an `id` and a `result: RESULT[PORT_ERROR, JSON]`: the worker's `ok` value, `Refused(text)` for its `error`, or why the port broke. A line that is not such a reply (`Malformed`), a reply to an id that does not wait (`Unknown(id)`), a line past the limit (`TooLong`) or the worker's end (`Exited(code)`) breaks the port: every request that waits gets that error at once, and `ask` gives `Closed` from then on. The port does not restart the worker, nor read its standard error (`ProcessErrorOutput`); the program decides both. `examples/port_echo` shows the whole loop.

## What is proven

- **Lines.** `LINES.feed(data)` gives the lines a chunk completes and the new unfinished line. The lines, oldest first, each with its line break, then the unfinished line, are exactly the old unfinished line followed by `data` (`LINE_TEXT.joined`); no line and no unfinished line holds a line break; the unfinished line stays within the limit. Lines are collected by a loop, so a chunk of many short lines needs no deep stack.
- **At most once.** A request is answered only while its id waits (`PORTS.answered` requires it), and the answer takes the id out of the table, so no request is answered twice. `ask` puts its id in the table; a broken port or one with no worker sends nothing.
- **Bounded.** At most 64 requests wait, and reading output never adds one; the worker's end leaves none.

`tests/gport.rs` checks these through a client that sees only the contracts, checks that four claims past them fail, and runs `tests/src/port_check.gdl` from scripts: replies split across chunks and out of order, `\r\n`, an `error` reply, a line that is not JSON, an unknown id, a line past the limit, an exit while requests wait, and a worker that does not start.
