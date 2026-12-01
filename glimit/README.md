# Gardel limits (`glimit`)

Limits on callers (Task H.16): a rate limiter, a retry schedule and a circuit breaker. Each is a small state machine whose promise is proven, and none reads a clock: time is a number the client counts, so a program decides where it comes from, such as a timer of its own.

```toml
[dependencies]
glimit = { path = "../glimit" }
```

## The types

| Type | What it is |
| :--- | :--- |
| `RATE_LIMITER[K]` | A token bucket for each key: `burst` requests at once, and `rate` more at each `refill`, up to `burst`, for at most `limit` keys at a time. `admits(k)` says whether a request of `k` may be granted now, and `take(k)` grants it. |
| `RETRY` | At most `tries` attempts. `backoff` waits `base` milliseconds after the first failure, doubled after each, up to `cap`; `delay(noise)` takes up to half of it off by random bytes the client read with `Random`. |
| `CIRCUIT_BREAKER` | Closed, it lets every call through; `threshold` failures in a row open it for `pause`, then one trial call is let through, half open. `allows(now)` before a call, `let_through(now)` when one is made, and `succeeded` or `failed(now)` when it ends. |

```eiffel
-- A refill each second, on a timer of the program's own.
if l.admits(caller) then serve(l.take(caller)) else too_many(l) end
```

`grest`'s `REST_ROUTE.limited` puts a `RATE_LIMITER[STRING]` in front of a route, answering `429`; `examples/api_gateway` retries an upstream that closes with no answer, and stops calling one that fails three times in a row.

## What is proven

- **No key is granted more than `burst` between two refills.** `admits(k)` implies `granted(k) < burst` (`under_burst`), `take(k)` adds one to `granted(k)` (`one_more`) and to no other key's (`granted_take_other`), and `refill` starts every count again (`granted_refill`).
- **The table stays within its limit.** `size <= limit` always, and `refill` frees the places of full buckets.
- **At most `tries` attempts.** `tried` requires `can_try`, and `attempts <= tries` always.
- **Each delay is within the cap.** `delay(noise) <= cap`, whatever the noise, and at least half of `backoff`.
- **When open, no call is let through before its time.** `is_open and now < reopens_at` implies `not allows(now)` (`shut`), and `let_through` on an open breaker happens only at its time (`on_time`); the failure that opens it sets `reopens_at` to `now + pause` (`opens`); half open, one trial call at a time (`one_trial`).

A client proves these through the contracts alone: `gardelc/tests/glimit.rs` has one that does, and four false claims that are refused (a third grant of a burst of three, a refill that must free a place, a third try no later than the base, a breaker open after one failure of two).

The limiter keeps its entries in a list, compared by `K`'s `equals`, rather than in a `MAP`: `MAP`'s laws about its size need `equals` to agree with `=`, which `STRING` does not promise. Its proofs are by induction over the list, and take seconds.

## Tests

`tests/cases.txt` has 145 cases, which `gardelc test glimit` runs: bursts, refills and the table's limit over runs of three keys, backoff to the cap, jitter from noise bytes, and the breaker through its states, each computed by a model in `tests/gen_cases.py`, not by `glimit`.

## Known limits

- Time is the client's: a refill or a breaker's clock needs a timer, or a `Clock` reading, of the client's own.
- `RATE_LIMITER` takes time linear in the number of keys it holds for each request.
- Bursts and rates are at most 1,000,000, a pause at most 10^12 of the client's units, and a time at most 10^15, so no sum overflows.
