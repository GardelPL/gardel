# Gardel time (`gtime`)

Days, instants and their text (Task H.11): the proleptic Gregorian calendar from 0001-01-01 to 9999-12-31, instants in UTC milliseconds, RFC 3339 and HTTP dates.

```toml
[dependencies]
gtime = { path = "../gtime" }
```

## The types

| Type | What it is |
| :--- | :--- |
| `DATE` | A year, month and day, with the invariant that the day exists. `to_days` counts days from 1970-01-01, `from_days` gives the day back, `weekday` is 1 for Monday to 7 for Sunday. |
| `INSTANT` | Milliseconds since 1970-01-01T00:00:00Z, as `IO.now` and the `Clock` event give them, with no leap seconds, from year 1 to year 9999. `plus(d)` is `None` past either end. |
| `DATE_TIME` | A `DATE` and a time of day in UTC, to the millisecond. `DATE_TIME.of(t)` and `x.instant` go between it and an `INSTANT`. |
| `DURATION` | A span in milliseconds, at most the span of the calendar either way. `plus` and `minus` are `None` past that, so no sum overflows. |
| `TIME_ERROR` | Why a text is not a time: `Malformed(offset)`, `NoSuchDate`, `NoSuchTime`, `LeapSecond`, `BadOffset` or `OutOfRange`. |

Parts that may not fit are checked by `TIME`: `TIME.date(y, m, d)`, `TIME.date_time(...)`, `TIME.instant(ms)` for a clock's reading, and `TIME.millis`, `seconds`, `minutes`, `hours` and `days` for spans. Each gives `None` when they do not fit. `CALENDAR` has the arithmetic: `is_leap`, `month_length`, `valid`, and the ends of the range.

```eiffel
match TIME.instant(now)
  case Some(t) then RFC3339.format(t)                 -- 2026-11-30T21:05:09.250Z
  case None then "before year 1 or after year 9999"
end
```

## Text

- `RFC3339.format(t)` writes UTC, with milliseconds when there are any: `2026-11-30T21:05:09Z`, `2026-11-30T21:05:09.250Z`.
- `RFC3339.parse(s)` reads `T` or `t` between the date and the time, a fraction of any length (digits past the third are dropped), and `Z`, `z` or an offset such as `+05:30`, which it converts to UTC. A leap second, `:60`, is refused, as an instant counts none.
- `HTTP_DATE.format(t)` writes the 29 bytes of HTTP's `Date` field (RFC 9110, IMF-fixdate): `Sun, 06 Nov 1994 08:49:37 GMT`. A server passes it to `ghttp`'s `HTTP_SERIALIZER.serialize_dated`.

## What is proven

- **Days are numbers.** `DATE.from_days(d.to_days) = d` (`round_trip`) and `DATE.from_days(n).to_days = n` for every `n` in range (`from_days`'s `back`).
- **In order.** A day `before` another has fewer days (`increasing`).
- **Instants are days and times.** `DATE_TIME.of(x.instant) = x` (`round_trip`) and `DATE_TIME.of(t).instant = t` (`of`'s `back`).
- **Text reads back.** `RFC3339.parse(RFC3339.format(t)) = Ok(t)` (`round_trip`).

The laws `round_trip` have triggers, so a client's proof uses them wherever their terms appear; `increasing` is named, as `check DATE.increasing(a, b) end`.

The calendar arithmetic divides by constants only, so the solver treats it as linear. `from_ordinal` splits a day's number into cycles of 400, 100, 4 and 1 years, and `CALENDAR.cycle` proves the days before a year from the same cycles, so the round trip needs no induction. Each of the proofs takes a few seconds; the package verifies from a fresh cache in about two minutes.

**Not proven:** that `HTTP_DATE.format` names the right day of the week (the cases check it), and that `parse` with an offset gives the instant the offset means (it is arithmetic in `RFC3339.at`, checked by the cases).

## Tests

`tests/cases.txt` has 472 cases, which `gardelc test gtime` runs: the leap year rules at every century boundary, the first day of every century, the end of every month, day numbers, and RFC 3339 and HTTP texts of instants across the whole range, each computed by Python's `datetime`, not by `gtime` (`tests/gen_cases.py` writes the file); and texts `parse` refuses, with the offset of a malformed one at each place it can be. `gardelc/tests/gtime.rs` also has a client that proves the round trips and the order of days through the contracts, three false claims that are refused, and a program that sends a dated answer with `ghttp`.
