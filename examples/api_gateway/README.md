# API Gateway Example (`api_gateway`)

A verified gateway in front of another service, on [`grest`](../../grest)'s async handlers and
[`ghttp`](../../ghttp)'s client: `GET /todos/:id` asks the upstream, a
[`todo_api`](../todo_api) say, for the same path, and answers with what it answers. While a
request waits for the upstream, the gateway goes on serving every other request.

| Request | Answer |
| :--- | :--- |
| `GET /health` | `200`, `ok`, from the gateway itself |
| `GET /todos/:id` | the upstream's status, media type and body for `GET /todos/:id` |
| ... when the upstream cannot be reached, closes with no answer, or answers what cannot be read | `502`, `{"error":"upstream unavailable"}` |
| ... when the upstream has not answered in 4 to 5 seconds | `504`, `{"error":"upstream timed out"}` |
| ... when 32 requests already wait | `503`, `{"error":"busy"}` |
| ... when the last 3 calls upstream failed, less than 10 s ago | `503`, `{"error":"upstream unavailable"}`, without asking the upstream |
| `GET /todos/:id` with an id that is not a number | `404`, without asking the upstream |

## How it works

`fetch_todo` is an `on_await` route. It gets a tag from the server, makes a
[`GATEWAY_CALL`](src/gateway_call.gdl) under that tag, and returns
`REST_OUTCOME.waiting(state, tag, [Connect, SetTimer], 5, 504)`: the request waits, the
gateway connects to the upstream, and the server answers `504` on its fifth sweep if nothing
else does. The tag also names the `Connect`, and plus one, the call's timer, as timer 0 is the
server's sweep.

The gateway's other events go to `wake`:

- `Connected(tag, c)`: the call sends its request on `c`, written by `HTTP_REQUEST_WRITER`
  with `Connection: close`.
- `Received(c, bytes)`: the call feeds them to `HTTP_CLIENT.receive`, and, once the answer is
  whole, answers the waiting request by its tag with `REST_WAKE.answering`, closes `c` and
  cancels its timer.
- `Closed(c)` or `SendFailed(c)`: `HTTP_CLIENT.closed` gives what came of the answer, or the
  request is answered `502`.
- `ConnectFailed(tag)`: `502`.
- The call's timer, after 8 s: the call ends and its connection is closed. Its request was
  answered `504` by then, so the answer given here is dropped by the server, as any answer to a
  request that no longer waits is.

The state, [`GATEWAY_CALLS`](src/gateway_calls.gdl), is the upstream's host and port, the calls in
flight, a clock and a circuit breaker.

## Names and chunks (Task H.14)

The upstream's host is the third argument, `127.0.0.1` when none is given. It may be a name,
which `Connect` looks up on a helper thread of the runtime, trying each of its addresses, IPv6
or IPv4, until one connects; or an address, IPv6 in brackets (`[::1]`). The request's `Host`
field names it. An answer may come in chunks, which `ghttp` joins into one body before the
gateway relays it with a `Content-Length`.

## Limits on the upstream (Task H.16)

- **A circuit breaker,** `glimit`'s `CIRCUIT_BREAKER`: a call that ends with no answer relayed
  (a failed connect, an answer that cannot be read, a timeout) is a failure, and any answer
  relayed a success. After 3 failures in a row, `fetch_todo` answers `503` with no call for 10
  seconds; then one trial call is made, and its success closes the breaker. Its clock counts
  the gateway's heartbeat, timer 2000000001, set by `init` and again each second by `wake`.
- **A retry,** `glimit`'s `RETRY`: an upstream that closes with no answer (`Unanswered`) is
  asked again, as the gateway sends only `GET`, at most three times in all, 100 ms and then
  200 ms later, on the timer `1000000001 + tag`. The waits take no jitter, as one request makes
  one call.

## What is proven

`gardelc --project examples/api_gateway --strict` proves, with only the contracts of `grest`,
`ghttp` and `gjson`:

- **At most 32 calls are upstream** (`GATEWAY_CALLS`'s invariant), and `wake` never adds one
  (`not_more`): only a request makes a call, and with 32 it is a `503`.
- **A request waits only under the tag it was given, and a call is made under it**
  (`fetch_todo`'s `own_tag`), so the server holds it.
- **Every wait has a timeout**, of 5 sweeps: `REST_OUTCOME.waiting` cannot be called without
  one from 1 to 30. A copy with `0` or `31` is refused (`timed`), which `cargo test` checks.
- **An answer goes only to a request a call was made for** (`wake`'s `answers_a_call`).
- **A closed upstream connection ends its call** (`wake`'s `freed`).
- **Each call's client side waits for its answer** (`GATEWAY_CALL`'s invariant), as
  `HTTP_CLIENT.receive` requires.
- **From `glimit`:** while the breaker is open, no call is made before its time; a call is
  tried at most three times, and no wait before a try is longer than 400 ms.
- From `grest`: the waiting table's limit, a closed client connection that frees its wait,
  a late answer that reaches no one, and the server's safety.

Not proven: that each call's timer is set, and cancelled when it ends; that an upstream's
answer goes to the request that asked for it rather than another call's (the tag is the
call's, but that the bytes on `c` are its call's answer is the runtime's). The socket test
checks both.

## Tests

`cargo test --test api_gateway` verifies the gateway, checks that a wait with no timeout or
one too long is refused, and runs it over real sockets against a fake upstream in the test,
which is also the first socket test of `ghttp`'s client:

- an answer relayed, its head and body read in two parts; a `404` relayed; an upstream that
  closes with no answer is a `502`;
- a slow upstream and a silent one: meanwhile, another connection gets `/health` and a relayed
  answer at once; both waiting requests get a `504` after 4 to 5 s; the slow upstream's answer
  at 6 s reaches no one, and its connection serves the next request; the silent upstream's
  connection is closed at 8 s;
- the request the upstream gets is the writer's, with the gateway's `Host` and a close;
- a dead upstream is a `502` at once.

Scripts of events (`GARDEL_EVENTS`) check the limits: with a dead upstream, three failed
connects are three `502`s, the next two requests are `503`s with no connect, and after ten
heartbeats a trial call connects; an upstream that closes with no answer is asked three times,
each after its timer, and the request is then answered `502`.

## Verify, build and run

From the repository root:

```powershell
gardelc --project examples/todo_api --strict
gardelc --project examples/api_gateway --strict
./build/todo_api_bin                 # on port 8091
./build/api_gateway_bin              # on port 8092, in front of 8091
./build/api_gateway_bin 9000 9001    # on port 9000, in front of 9001
./build/api_gateway_bin 9000 80 api.example.com   # in front of a host by name
```

In another terminal:

```powershell
curl.exe -i -X POST --data '{\"title\":\"milk\"}' http://127.0.0.1:8091/todos
curl.exe -i http://127.0.0.1:8092/todos/1
curl.exe -i http://127.0.0.1:8092/health
```

## Known limits

- The upstream speaks plain HTTP: TLS waits for Task H.15. Its name is looked up anew for
  each call, as the runtime keeps no cache.
- One call per request, and one request per call: the gateway does not pool its upstream
  connections.
- An upstream's answer longer than 64 KiB, or not UTF-8, is a `502`, as a `grest` response
  holds text of at most 64 KiB. Its fields other than `Content-Type` are not passed on, and a
  media type other than JSON is passed on as plain text.
- A connection whose request waits reads nothing else until its answer: requests pipelined
  after it are not answered and the connection closes after the answer (`grest`'s limit).
