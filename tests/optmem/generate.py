#!/usr/bin/env python3
"""Write the OptMem memory tests/optmem.rs imports, built by OptMem itself from synthetic text.

usage: generate.py <path to OptMem's memo script>

OptMem runs with MEMORY_DIR set to a fresh temporary directory, never on a real memory. It
imports 200 dated memories, then writes every summary its naps ask for.

  store/     the memory directory: LOG.txt, TREE/<size>, and a config that sets PART_CHARS,
             written in the layout mnemosyne's export writes, so an export reproduces the
             whole directory
  wake.txt   the memory and summary lines of OptMem's wake document, part by part, with a
             blank line between parts
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MEMORIES = 200
# small parts, so the 96-line document needs several
PART_CHARS = 8000
CONFIG = (
    "# The knobs of the mnemosyne memory this was exported from.\n"
    "# OptMem reads each NAME = VALUE line and ignores what follows a #.\n"
    "WAKE_LINES = 96\n"
    "ENTRY_CHARS = 280\n"
    "PART_CHARS = %d\n"
    "PART_LINES = 500\n" % PART_CHARS
)
WORDS = (
    "build cache deploy schema index lease retry snapshot queue shard replica commit branch "
    "review latency budget fixture parser socket daemon kernel module tensor gradient "
    "café naïve façade résumé → ≥ λ"
).split()


class Words:
    """A fixed stream of words, the same on every run and every Python."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) % 2**64
        return WORDS[(self.state >> 33) % len(WORDS)]

    def line(self, head, limit):
        target = 60 + (self.state >> 40) % (limit - 60)
        out = head
        while True:
            word = self.next()
            if len((out + " " + word).encode()) > target:
                return out
            out += " " + word


def memo(script, env, *args):
    done = subprocess.run([script, *args], env=env, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit("memo %s failed:\n%s%s" % (" ".join(args), done.stdout, done.stderr))
    return done.stdout


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.split("\n\n")[1])
    script = sys.argv[1]
    with tempfile.TemporaryDirectory() as tmp:
        memory = Path(tmp) / "memory"
        env = dict(os.environ, MEMORY_DIR=str(memory))
        memo(script, env, "init")
        (memory / "config").write_text(CONFIG)

        words = Words(7)
        lines = []
        for i in range(MEMORIES):
            day = "2025-%02d-%02d" % (3 + i // 84, 1 + (i // 3) % 28)
            lines.append("%s %s" % (day, words.line("memory %d:" % i, 280)))
        source = Path(tmp) / "memories.txt"
        source.write_text("\n".join(lines) + "\n")
        memo(script, env, "import", str(source))

        while True:
            asked = re.search(r'nap (\d+)-(\d+) "', memo(script, env, "nap"))
            if not asked:
                break
            lo, hi = asked.groups()
            memo(script, env, "nap", "%s-%s" % (lo, hi), words.line("%s-%s:" % (lo, hi), 280))

        parts, part, t = [], 1, None
        while True:
            out = memo(script, env, "wake", str(part), *([str(t)] if t else []))
            parts.append([line for line in out.splitlines() if line.startswith("#")])
            more = re.search(r"wake (\d+) (\d+)$", out.rstrip())
            if not more:
                break
            part, t = int(more.group(1)), int(more.group(2))
        (HERE / "wake.txt").write_text("\n\n".join("\n".join(p) for p in parts) + "\n")

        store = HERE / "store"
        shutil.rmtree(store, ignore_errors=True)
        (store / "TREE").mkdir(parents=True)
        for path in [memory / "LOG.txt", memory / "config", *sorted((memory / "TREE").iterdir())]:
            shutil.copyfile(path, store / path.relative_to(memory))


if __name__ == "__main__":
    main()
