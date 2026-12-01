#!/usr/bin/env python3
"""Write the fixtures tests/golden.rs checks, computed by OptMem's own functions.

usage: generate.py <path to OptMem's memo script>

The script is loaded as a module and only its pure functions run: cover, pending,
pending_count and paginate. The fixtures hold numbers only.

  cover.txt     <budget> <t> <size>x<run> ...   the spans cover(t, budget) returns,
                                                 as runs of equal sizes from memory 0
  pending.txt   <t> <size>:<len>,... = <lo>-<hi> ... ; <count>
                                                 pending() in order, and pending_count()
  paginate.txt  <part_bytes> <part_lines> <line bytes>,... = <lines per part>,...
"""

import importlib.machinery
import importlib.util
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
BUDGETS = [96, 5, 13]
EVERY_T_UP_TO = 320
LARGEST_T = 100_000


def load(path):
    loader = importlib.machinery.SourceFileLoader("optmem", path)
    spec = importlib.util.spec_from_loader("optmem", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def runs(sizes):
    out = []
    for size in sizes:
        if out and out[-1][0] == size:
            out[-1][1] += 1
        else:
            out.append([size, 1])
    return " ".join("%dx%d" % (size, run) for size, run in out)


def cover_cases(rng):
    ts = set(range(EVERY_T_UP_TO + 1))
    power = 1
    while power <= LARGEST_T:
        ts.update(t for t in (power - 1, power, power + 1) if 0 <= t <= LARGEST_T)
        power *= 2
    ts.add(LARGEST_T)
    ts.update(rng.randint(EVERY_T_UP_TO + 1, LARGEST_T) for _ in range(300))
    return sorted(ts)


def cover_fixture(optmem, rng):
    lines = []
    for budget in BUDGETS:
        for t in cover_cases(rng):
            blocks = optmem.cover(t, budget)
            lo = 0
            for a, b in blocks:
                assert a == lo, "cover leaves a gap"
                lo = b
            assert lo == t, "cover does not reach t"
            lines.append(("%d %d %s" % (budget, t, runs(b - a for a, b in blocks))).rstrip())
    return lines


def pending_fixture(optmem, rng):
    def case(t, levels):
        optmem.count = lambda path, rec: levels.get(int(Path(path).name), 0)
        blocks = optmem.pending("levels", t)
        count = optmem.pending_count("levels", t)
        state = ",".join("%d:%d" % kv for kv in sorted(levels.items())) or "-"
        ids = " ".join("%d-%d" % (a, b - 1) for a, b in blocks)
        return "%d %s = %s ; %d" % (t, state, ids, count)

    def full(t):
        levels, size = {}, 2
        while size <= t:
            levels[size] = t // size
            size *= 2
        return levels

    cases = [(0, {}), (1, {}), (2, {}), (3, {}), (37, {}), (100, full(100))]
    cases.append((37, {2: 18, 4: 3, 8: 1}))
    cases.append((64, {2: 32, 4: 16, 8: 8, 16: 3}))
    # a snapshot older than the store: levels hold more than t needs
    cases.append((40, {2: 30, 4: 12, 8: 2}))
    for _ in range(30):
        t = rng.randint(0, 300)
        levels = {size: rng.randint(0, have + 2) for size, have in full(t).items()}
        cases.append((t, levels))
    return [case(t, levels) for t, levels in cases]


def paginate_fixture(optmem, rng):
    def case(part_bytes, part_lines, sizes):
        optmem.PART_CHARS, optmem.PART_LINES = part_bytes, part_lines
        # two-byte characters, so the split counts bytes, not characters
        text = ["é" * (n // 2) + "x" * (n % 2) for n in sizes]
        assert [len(line.encode()) for line in text] == sizes
        parts = optmem.paginate(text)
        return "%d %d %s = %s" % (
            part_bytes,
            part_lines,
            ",".join(map(str, sizes)) or "-",
            ",".join(str(len(part)) for part in parts) or "-",
        )

    cases = [case(20_000, 500, []), case(20_000, 500, [280] * 96), case(20_000, 500, [0] * 1200)]
    cases.append(case(20_000, 500, [279] * 150))
    for _ in range(60):
        part_bytes = rng.choice([1, 10, 50, 100, 281, 1000])
        part_lines = rng.choice([1, 2, 3, 7, 500])
        sizes = [rng.randint(0, 120) for _ in range(rng.randint(0, 40))]
        cases.append(case(part_bytes, part_lines, sizes))
    return cases


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.split("\n\n")[1])
    optmem = load(sys.argv[1])
    for name, fixture in [("cover", cover_fixture), ("pending", pending_fixture), ("paginate", paginate_fixture)]:
        lines = fixture(optmem, random.Random(name))
        (HERE / ("%s.txt" % name)).write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
