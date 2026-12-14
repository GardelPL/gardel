# port_echo

A reactive program that drives a Python worker through [`gport`](../../gport/README.md) (Task G.8). It sends each line of its standard input to `worker.py` and prints each reply as it comes.

```
port_echo [<python> [<worker>]]     by default python3 and worker.py
```

## Build and run

From the repository root (`gardelc` builds into `build` under the directory it runs in):

```
$ gardelc --project examples/port_echo
$ cd examples/port_echo
$ printf 'hello\nworld\n' | ../../build/port_echo_bin python3
{"echo":"hello","length":5}
{"echo":"world","length":5}
```

On Windows, give `python` if `python3` is the Store's alias.

## What it does

- It starts `<python> -u <worker>`. The `-u` matters: without it, Python holds its replies in a buffer and the program waits for them.
- Each line of input becomes the request `{"body":{"text":line},"id":n}`. `worker.py` answers `{"id":n,"ok":{"echo":line,"length":n}}`, and the program prints the `ok` value as JSON with its keys sorted.
- Up to 64 requests wait at once. A new line is read only when there is room, so a long input never fills the table.
- Each line the worker writes on standard error is logged as `warn: worker: ...`.
- At the end of its input it closes the worker's input. It stops with 0 once the worker has exited with 0 and nothing waits.
- Otherwise it stops with 1 and says why on standard error. That happens when the worker cannot start, breaks the protocol, or exits with requests waiting or with a code other than 0. If the worker never answered, the reason ends with "is Python installed? give its name as the first argument".

## Record and replay

```
$ printf 'hello\n' | GARDEL_RECORD=run.log ../../build/port_echo_bin python3
$ GARDEL_REPLAY=run.log ../../build/port_echo_bin
{"echo":"hello","length":5}
```

A replay starts no process: it reads the worker's output from the log. `gardelc/tests/port_echo.rs` replays a recording with the interpreter's name changed to one that does not exist.

## Files

| File | What it holds |
| :--- | :--- |
| `src/port_echo.gdl` | `PORT_ECHO`, the program |
| `src/echo_state.gdl` | `ECHO_STATE`, what it keeps between events: the `PORT`, the worker's unfinished line of standard error (a `gport` `LINES`), and three flags |
| `worker.py` | the worker, about 20 lines of standard library |
