"""Write gtime/tests/cases.txt, each expected value computed by Python's datetime, not by gtime.

    python -I gtime/tests/gen_cases.py gtime/tests/cases.txt

The random instants and days come from a fixed seed, so the file comes out the same each time.
"""
import calendar
import datetime as dt
import random
import sys

EPOCH = dt.datetime(1970, 1, 1)
FIRST = -62135596800000
LAST = 253402300799999
DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]


def when(ms):
    return EPOCH + dt.timedelta(milliseconds=ms)


def rfc(ms):
    t = when(ms)
    s = "%04d-%02d-%02dT%02d:%02d:%02d" % (t.year, t.month, t.day, t.hour, t.minute, t.second)
    milli = t.microsecond // 1000
    return s + (".%03d" % milli if milli else "") + "Z"


def http(ms):
    t = when(ms)
    return "%s, %02d %s %04d %02d:%02d:%02d GMT" % (DAYS[t.weekday()], t.day, MONTHS[t.month - 1], t.year,
                                                  t.hour, t.minute, t.second)


def millis_of(t):
    d = t - EPOCH
    return (d.days * 86400 + d.seconds) * 1000 + d.microseconds // 1000


def date_case(y, m, d):
    try:
        x = dt.date(y, m, d)
    except ValueError:
        return "date %d %d %d => none" % (y, m, d)
    n = (x - dt.date(1970, 1, 1)).days
    return "date %d %d %d => days %d weekday %d leap %s" % (y, m, d, n, x.isoweekday(),
                                                          "yes" if calendar.isleap(y) else "no")


def days_case(n):
    try:
        x = dt.date(1970, 1, 1) + dt.timedelta(days=n)
    except OverflowError:
        return "days %d => none" % n
    return "days %d => %04d-%02d-%02d" % (n, x.year, x.month, x.day)


def in_range(ms):
    return FIRST <= ms <= LAST


out = [
    "# Cases for GTIME_TEST, which `gardelc test gtime` sends on standard input.",
    "#",
    "# Each line is a command, ` => `, and what `gtime` gives for it (see `src/gtime_text.gdl`).",
    "# The expected values were computed by Python's `datetime`, not by `gtime`: `gen_cases.py` writes",
    "# this file.",
    "",
    "# The leap year rules at every century boundary, and the days around 29 February.",
]
for y in [1, 4, 100, 200, 300, 400, 1600, 1700, 1800, 1900, 2000, 2004, 2023, 2024, 2100, 2200, 2300, 2400, 9996, 9999]:
    out.append(date_case(y, 2, 28))
    out.append(date_case(y, 2, 29))
    out.append(date_case(y, 3, 1))
out.append("")
out.append("# The first and last days, each new century, and the epoch.")
for c in range(1, 10000, 100):
    out.append(date_case(c, 1, 1))
for y, m, d in [(1, 1, 1), (9999, 12, 31), (1969, 12, 31), (1970, 1, 1), (1970, 1, 2), (2000, 1, 1),
                (1999, 12, 31), (2026, 11, 30), (1582, 10, 4), (1582, 10, 15)]:
    out.append(date_case(y, m, d))
out.append("")
out.append("# The end of every month of a leap year and of a common year.")
for y in [2023, 2024]:
    for m in range(1, 13):
        last = calendar.monthrange(y, m)[1]
        out.append(date_case(y, m, last))
        out.append(date_case(y, m, last + 1))
out.append("")
out.append("# No such day.")
for y, m, d in [(0, 1, 1), (10000, 1, 1), (2024, 0, 1), (2024, 13, 1), (2024, 1, 0), (2024, 4, 31),
                (1900, 2, 29), (2100, 2, 29), (2023, 2, 29)]:
    out.append(date_case(y, m, d))
out.append("")
out.append("# Days from the epoch, and the ends of the range.")
for n in [0, 1, -1, 59, 60, 365, 366, 10957, 11016, 11017, -719162, -719163, 2932896, 2932897, -25567, 47482]:
    out.append(days_case(n) if -719162 <= n <= 2932896 else "days %d => none" % n)
random.seed(11)
for _ in range(30):
    out.append(days_case(random.randint(-719162, 2932896)))
out.append("")
out.append("# RFC 3339 and HTTP dates of instants: whole seconds, milliseconds, before the epoch,")
out.append("# and the ends of the range.")
samples = [0, 1, -1, 999, 1000, -1000, 951782400000, 951868799999, 784111777000, 1796072709250,
           FIRST, LAST, FIRST + 1, LAST - 999, -86400000, -62135596800001, 253402300800000]
for _ in range(25):
    samples.append(random.randint(FIRST, LAST))
for ms in samples:
    if in_range(ms):
        out.append("format %d => %s" % (ms, rfc(ms)))
        out.append("http %d => %s" % (ms, http(ms)))
    else:
        out.append("format %d => none" % ms)
        out.append("http %d => none" % ms)
out.append("")
out.append("# What format writes, parse reads back.")
for ms in samples:
    if in_range(ms):
        out.append("parse %s => %d %s" % (rfc(ms), ms, rfc(ms)))
out.append("")
out.append("# Parsing: lower case letters, fractions of any length, and offsets.")


def parse_ok(text, y, mo, d, h, mi, s, milli, offset_minutes):
    t = dt.datetime(y, mo, d, h, mi, s, milli * 1000) - dt.timedelta(minutes=offset_minutes)
    ms = millis_of(t)
    return "parse %s => %d %s" % (text, ms, rfc(ms))


out.append(parse_ok("2026-11-30t21:05:09z", 2026, 11, 30, 21, 5, 9, 0, 0))
out.append(parse_ok("2026-11-30T21:05:09.2Z", 2026, 11, 30, 21, 5, 9, 200, 0))
out.append(parse_ok("2026-11-30T21:05:09.25Z", 2026, 11, 30, 21, 5, 9, 250, 0))
out.append(parse_ok("2026-11-30T21:05:09.250Z", 2026, 11, 30, 21, 5, 9, 250, 0))
out.append(parse_ok("2026-11-30T21:05:09.2509999Z", 2026, 11, 30, 21, 5, 9, 250, 0))
out.append(parse_ok("2026-11-30T21:05:09.000Z", 2026, 11, 30, 21, 5, 9, 0, 0))
out.append(parse_ok("2026-11-30T22:05:09+01:00", 2026, 11, 30, 22, 5, 9, 0, 60))
out.append(parse_ok("2026-11-30T16:05:09-05:00", 2026, 11, 30, 16, 5, 9, 0, -300))
out.append(parse_ok("2026-12-01T02:35:09.5+05:30", 2026, 12, 1, 2, 35, 9, 500, 330))
out.append(parse_ok("2026-11-30T21:05:09+00:00", 2026, 11, 30, 21, 5, 9, 0, 0))
out.append(parse_ok("2026-11-30T21:05:09-00:00", 2026, 11, 30, 21, 5, 9, 0, 0))
out.append(parse_ok("2000-01-01T00:30:00+23:59", 2000, 1, 1, 0, 30, 0, 0, 1439))
out.append(parse_ok("1969-12-31T23:59:59.999Z", 1969, 12, 31, 23, 59, 59, 999, 0))
out.append(parse_ok("0001-01-01T00:00:00Z", 1, 1, 1, 0, 0, 0, 0, 0))
out.append(parse_ok("9999-12-31T23:59:59.999Z", 9999, 12, 31, 23, 59, 59, 999, 0))
out.append(parse_ok("0001-01-01T05:00:00+05:00", 1, 1, 1, 5, 0, 0, 0, 300))
out.append(parse_ok("9999-12-31T18:59:59-05:00", 9999, 12, 31, 18, 59, 59, 0, -300))
out.append("")
out.append("# Refused.")
refused = [
    ("2024-02-30T00:00:00Z", "NoSuchDate"), ("2023-02-29T00:00:00Z", "NoSuchDate"),
    ("1900-02-29T00:00:00Z", "NoSuchDate"), ("0000-01-01T00:00:00Z", "NoSuchDate"),
    ("2024-13-01T00:00:00Z", "NoSuchDate"), ("2024-00-10T00:00:00Z", "NoSuchDate"),
    ("2024-01-01T24:00:00Z", "NoSuchTime"), ("2024-01-01T23:60:00Z", "NoSuchTime"),
    ("2024-01-01T23:59:61Z", "NoSuchTime"), ("2016-12-31T23:59:60Z", "LeapSecond"),
    ("2024-01-01T00:00:00+24:00", "BadOffset"), ("2024-01-01T00:00:00+01:60", "BadOffset"),
    ("0001-01-01T00:00:00+00:01", "OutOfRange"), ("9999-12-31T23:59:59-00:01", "OutOfRange"),
    ("", "Malformed at 0"), ("x", "Malformed at 0"), ("2024", "Malformed at 4"),
    ("2024-1-01T00:00:00Z", "Malformed at 6"), ("2024-01-01 00:00:00Z", "Malformed at 10"),
    ("2024-01-01T00:00:00", "Malformed at 19"), ("2024-01-01T00:00Z", "Malformed at 16"),
    ("2024-01-01T00:00:00.Z", "Malformed at 20"), ("2024-01-01T00:00:00ZZ", "Malformed at 20"),
    ("2024-01-01T00:00:00+0100", "Malformed at 22"), ("2024-01-01T00:00:00+01:00x", "Malformed at 25"),
    ("2024-01-01T00:00:00+1:00", "Malformed at 21"), ("2024-01-01T00:00:00UTC", "Malformed at 19"),
    ("2024-01-01T00:00:00.123", "Malformed at 23"),
]
DESCRIBE = {"Malformed": "not a time", "NoSuchDate": "no such date", "NoSuchTime": "no such time of day",
            "LeapSecond": "a leap second", "BadOffset": "no such offset from UTC", "OutOfRange": "outside years 1 to 9999"}
good = "2024-01-01T00:00:00Z"
for k in range(19):
    refused.append((good[:k] + "x" + good[k + 1:], "Malformed at %d" % k))
for text, what in refused:
    out.append("parse %s => error %s: %s" % (text, what, DESCRIBE[what.split()[0]]))
out.append("")
out.append("# Moving an instant, and spans.")
for ms, d in [(0, 1000), (0, -1), (LAST, 1), (FIRST, -1), (LAST, 0), (FIRST, LAST - FIRST), (0, 86400000)]:
    r = ms + d
    out.append("plus %d %d => %s" % (ms, d, str(r) if in_range(r) else "none"))
for a, b in [(0, 1000), (1000, 0), (FIRST, LAST), (LAST, FIRST)]:
    out.append("span %d %d => %d" % (a, b, b - a))

open(sys.argv[1], "w", encoding="utf-8", newline="\n").write("\n".join(out) + "\n")
print(len([l for l in out if " => " in l]), "cases")
