"""Write glimit/tests/cases.txt, each expected value computed by a model in this file, not by glimit.

    python -I glimit/tests/gen_cases.py glimit/tests/cases.txt
"""
import random
import sys


def limit(b, r, l, ops):
    if not (1 <= b <= 1000000 and r <= 1000000):
        return "none"
    entries = []  # [key, tokens, spent], newest first
    out = []
    for op in ops:
        if op == "|":
            kept = []
            for k, t, s in entries:
                if t + r < b:
                    kept.append([k, t + r, 0])
            entries = kept
            out.append("|")
            continue
        e = next((e for e in entries if e[0] == op), None)
        if e is not None:
            if e[1] > 0:
                e[1] -= 1
                e[2] += 1
                out.append("+")
            else:
                out.append("-")
        elif len(entries) < l:
            entries.insert(0, [op, b - 1, 1])
            out.append("+")
        else:
            out.append("-")
    out.append("size %d" % len(entries))
    return " ".join(out)


def backoff(base, cap, made):
    if made == 0:
        return 0
    d = base
    for _ in range(made - 1):
        d = cap if 2 * d >= cap else 2 * d
    return d


def retry(n, base, cap):
    if not (1 <= n <= 1000 and base <= cap <= 86400000):
        return "none"
    return " ".join([str(backoff(base, cap, m)) for m in range(n)] + ["end"])


def delay(n, base, cap, fails, hexnoise):
    if not (1 <= n <= 1000 and base <= cap <= 86400000):
        return "none"
    made = min(fails, n)
    d = backoff(base, cap, made)
    noise = b"" if hexnoise == "-" else bytes.fromhex(hexnoise)
    v = 0
    for x in noise[:4]:
        v = v * 256 + x
    return str(d - v % (d // 2 + 1))


def breaker(threshold, pause, ops):
    if not (1 <= threshold <= 1000000 and pause <= 1000000000000):
        return "none"
    state = ("closed", 0)
    out = []

    def text(s):
        if s[0] == "closed":
            return "closed:%d" % s[1]
        if s[0] == "open":
            return "open:%d" % s[1]
        return "trying" if s[1] else "half"

    for op in ops:
        t = int(op.split("@")[1]) if "@" in op else 0
        if op == "ok":
            state = ("closed", 0)
            out.append(text(state))
        elif op.startswith("fail@"):
            if t > 1000000000000000:
                out.append("none")
                break
            if state[0] == "closed":
                f = state[1] + 1
                state = ("open", t + pause) if f >= threshold else ("closed", f)
            elif state[0] == "half":
                state = ("open", t + pause)
            out.append(text(state))
        elif op.startswith("call@"):
            if state[0] == "closed":
                out.append("+")
            elif state[0] == "open":
                if t >= state[1]:
                    state = ("half", True)
                    out.append("+")
                else:
                    out.append("-")
            else:
                if not state[1]:
                    state = ("half", True)
                    out.append("+")
                else:
                    out.append("-")
    return " ".join(out)


out = [
    "# Cases for GLIMIT_TEST, which `gardelc test glimit` sends on standard input.",
    "#",
    "# Each line is a command, ` => `, and what `glimit` gives for it (see `src/glimit_text.gdl`).",
    "# The expected values were computed by a model in `gen_cases.py`, not by `glimit`.",
    "",
    "# A token bucket per key: the burst at once, then nothing until a refill.",
]


def case(line, value):
    out.append("%s => %s" % (line, value))


def lim(b, r, l, ops):
    case("limit %d %d %d %s" % (b, r, l, " ".join(ops)), limit(b, r, l, ops))


lim(3, 1, 10, ["a"] * 5)
lim(3, 1, 10, ["a"] * 4 + ["|", "a", "a"])
lim(3, 1, 10, ["a"] * 3 + ["|", "|", "|", "a", "a", "a", "a"])
lim(1, 1, 10, ["a", "a", "|", "a", "a", "|", "|", "a"])
lim(2, 2, 10, ["a", "b", "a", "b", "a", "b", "|", "a", "a", "a"])
lim(5, 0, 10, ["a"] * 6 + ["|", "a", "|", "a"])
lim(1000000, 1000000, 1, ["a", "|", "a"])
out.append("")
out.append("# The table's limit: a new key waits for a refill to free a place.")
lim(2, 1, 2, ["a", "b", "c", "a", "|", "c", "|", "|", "c"])
lim(2, 2, 2, ["a", "b", "c", "|", "c", "d"])
lim(1, 0, 0, ["a", "b"])
lim(3, 1, 1, ["a", "|", "|", "b"])
out.append("")
out.append("# Refused: a burst of 0, or more than a million.")
lim(0, 1, 10, ["a"])
lim(1000001, 1, 10, ["a"])
lim(1, 1000001, 10, ["a"])
out.append("")
out.append("# Random runs of three keys.")
random.seed(16)
for _ in range(40):
    b = random.randint(1, 4)
    r = random.randint(0, 3)
    l = random.randint(0, 3)
    ops = [random.choice(["a", "b", "c", "a", "b", "|"]) for _ in range(random.randint(1, 20))]
    lim(b, r, l, ops)
out.append("")
out.append("# Backoff: none before the first attempt, then the base, doubled up to the cap.")
for n, base, cap in [(1, 100, 1000), (5, 100, 1000), (8, 100, 1000), (6, 100, 250), (4, 0, 0), (4, 0, 100),
                     (3, 1000, 1000), (40, 1, 86400000), (3, 86400000, 86400000), (12, 3, 7000)]:
    case("retry %d %d %d" % (n, base, cap), retry(n, base, cap))
for n, base, cap in [(0, 100, 1000), (1001, 1, 1), (3, 200, 100), (3, 1, 86400001)]:
    case("retry %d %d %d" % (n, base, cap), retry(n, base, cap))
out.append("")
out.append("# Jitter: up to half the backoff taken off, by the noise bytes.")
for n, base, cap, fails, noise in [(5, 100, 1000, 0, "-"), (5, 100, 1000, 1, "-"), (5, 100, 1000, 1, "00"),
                                   (5, 100, 1000, 1, "ff"), (5, 100, 1000, 3, "0102"), (5, 100, 1000, 3, "010203"), (5, 100, 1000, 3, "ff0000"),
                                   (5, 100, 1000, 3, "0000c8"), (5, 100, 1000, 3, "00c800"), (5, 100, 1000, 3, "ffffffff"),
                                   (5, 100, 1000, 3, "ffffffffff"), (5, 100, 1000, 9, "33"), (5, 100, 1000, 4, "-"),
                                   (5, 1, 1000, 1, "01"), (5, 1, 1000, 1, "02"), (5, 0, 0, 3, "ff"),
                                   (3, 86400000, 86400000, 2, "12345678")]:
    case("delay %d %d %d %d %s" % (n, base, cap, fails, noise), delay(n, base, cap, fails, noise))
for _ in range(20):
    base = random.randint(0, 5000)
    cap = random.randint(base, 100000)
    n = random.randint(1, 10)
    fails = random.randint(0, 12)
    noise = "".join("%02x" % random.randint(0, 255) for _ in range(random.randint(0, 6))) or "-"
    case("delay %d %d %d %d %s" % (n, base, cap, fails, noise), delay(n, base, cap, fails, noise))
out.append("")
out.append("# The breaker: open after the threshold, shut until its time, one trial half open.")


def brk(t, p, ops):
    case("breaker %d %d %s" % (t, p, " ".join(ops)), breaker(t, p, ops))


brk(3, 10, ["call@0", "fail@0", "call@1", "fail@1", "call@2", "fail@2", "call@3", "call@11", "call@12", "call@13",
            "ok", "call@14"])
brk(3, 10, ["fail@0", "fail@1", "ok", "fail@2", "fail@3", "call@4"])
brk(1, 5, ["call@0", "fail@0", "call@4", "call@5", "call@5", "fail@6", "call@10", "call@11", "ok", "call@11"])
brk(2, 0, ["fail@7", "fail@7", "call@7", "call@7", "fail@7", "call@7"])
brk(2, 100, ["fail@0", "fail@0", "fail@50", "call@99", "call@100"])
brk(1, 1000000000000, ["fail@1000000000000000", "call@1000000000000000", "call@1001000000000000"])
brk(1, 1, ["call@1000000000000001", "fail@1000000000000001"])
brk(0, 5, ["call@0"])
brk(1, 1000000000001, ["call@0"])
for _ in range(30):
    t = random.randint(1, 3)
    p = random.randint(0, 10)
    now = 0
    ops = []
    for _ in range(random.randint(1, 16)):
        now += random.randint(0, 4)
        ops.append(random.choice(["call@%d" % now, "call@%d" % now, "fail@%d" % now, "ok"]))
    brk(t, p, ops)

open(sys.argv[1], "w", encoding="utf-8", newline="\n").write("\n".join(out) + "\n")
print(len([l for l in out if " => " in l]), "cases")
