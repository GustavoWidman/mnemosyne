{ self }:
{
  name = "mnemosyne";

  nodes.machine =
    { pkgs, ... }:
    {
      imports = [ self.nixosModules.default ];
      services.mnemosyne = {
        enable = true;
        # short, so the nap round below gets the blocks the notes' replies handed out
        leaseSeconds = 1;
      };
      environment.systemPackages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
    };

  testScript = ''
    import re

    SHELLS, NOTES = 4, 25
    LOG_RECORD = 320

    def wake():
        """Every memory and summary line of the wake document, following each part."""
        lines, args = [], "wake"
        while True:
            text = machine.succeed(f"mnem {args}")
            lines += [line for line in text.splitlines() if line.startswith("#")]
            more = re.search(r"Read on: \S+ wake (\d+) (\d+)$", text.strip())
            if not more:
                assert "End of memory." in text, text
                return lines
            args = f"wake {more.group(1)} {more.group(2)}"

    machine.wait_for_unit("mnemosyne.service")
    machine.wait_for_open_port(45732)

    with subtest("only init creates the memory"):
        refused = machine.fail("mnem note 'too early' 2>&1")
        assert "mnem init" in refused, refused
        machine.succeed("mnem init")

    with subtest("notes from parallel shells get dense ids and none is lost or doubled"):
        machine.succeed(
            "pids=; "
            f"for s in $(seq 1 {SHELLS}); do "
            f"  (for n in $(seq 1 {NOTES}); do mnem note \"shell $s note $n\" >/dev/null || exit 1; done) & "
            "  pids=\"$pids $!\"; "
            "done; "
            "for p in $pids; do wait $p || exit 1; done"
        )
        machine.succeed("mnem export /tmp/notes")
        log = machine.succeed("cat /tmp/notes/LOG.txt").encode()
        total = SHELLS * NOTES
        assert len(log) == total * LOG_RECORD, len(log)
        texts = []
        for i in range(total):
            record = log[i * LOG_RECORD:(i + 1) * LOG_RECORD].decode().rstrip()
            head, _, rest = record.partition(" ")
            assert head == f"#{i}", record
            texts.append(rest.partition(" ")[2])
        expected = {f"shell {s} note {n}" for s in range(1, SHELLS + 1) for n in range(1, NOTES + 1)}
        assert sorted(texts) == sorted(expected), texts

    with subtest("a nap round writes every summary"):
        machine.sleep(2)
        # each saved summary's reply hands this agent the next block
        saved, reply = 0, machine.succeed("mnem nap")
        while asked := re.search(r'nap (\d+-\d+) "', reply):
            block = asked.group(1)
            reply = machine.succeed(f"mnem nap {block} 'summary of {block}'")
            saved += 1
        blocks = sum(total // 2**k for k in range(1, total.bit_length()))
        assert saved == blocks, (saved, blocks)

    with subtest("after a restart, wake covers every memory"):
        machine.systemctl("restart mnemosyne.service")
        machine.wait_for_unit("mnemosyne.service")
        machine.wait_for_open_port(45732)
        lines = wake()
        assert any("summary of" in line for line in lines), lines
        covered = 0
        for line in lines:
            span = line.split(" ", 1)[0][1:]
            lo, _, hi = span.partition("-")
            assert int(lo) == covered, (covered, line)
            covered = int(hi or lo) + 1
        assert covered == total, covered

    with subtest("export writes an OptMem memory directory"):
        machine.succeed("mnem export /tmp/optmem")
        assert machine.succeed("stat -c %s /tmp/optmem/LOG.txt").strip() == str(total * LOG_RECORD)
        assert machine.succeed("stat -c %s /tmp/optmem/TREE/2").strip() == str(total // 2 * 288)
        config = machine.succeed("cat /tmp/optmem/config")
        assert "WAKE_LINES = 96" in config, config
  '';
}
