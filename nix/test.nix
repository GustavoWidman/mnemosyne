{ self }:
let
  token = "vm-test-token-not-a-secret";
  password = "hunter2";

  # the same server in another access mode, with mnem's token in every shell
  server =
    access:
    { pkgs, ... }:
    let
      mnemosyne = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
    in
    {
      imports = [ self.nixosModules.default ];
      services.mnemosyne = {
        enable = true;
        inherit access;
        leaseSeconds = 1;
        tokensFile = "${pkgs.writeText "tokens" "vm ${builtins.hashString "sha256" token}\n"}";
        passwordHashFile = "${pkgs.runCommand "password-hash" { } ''
          printf '%s' ${password} | ${mnemosyne}/bin/mnemosyned password-hash > $out
        ''}";
      };
      environment.systemPackages = [
        mnemosyne
        pkgs.curl
      ];
      environment.variables.MNEMOSYNE_TOKEN = token;
    };
in
{
  name = "mnemosyne";

  nodes.machine = server "password";
  nodes.public = server "public";

  testScript = ''
    import re
    import uuid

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

    API = "http://127.0.0.1:45732"
    JSON = "-H 'content-type: application/json'"

    start_all()
    for server in (machine, public):
        server.wait_for_unit("mnemosyne.service")
        server.wait_for_open_port(45732)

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
        exported = machine.succeed("cat /tmp/notes/LOG.txt").encode()
        total = SHELLS * NOTES
        assert len(exported) == total * LOG_RECORD, len(exported)
        texts = []
        for i in range(total):
            record = exported[i * LOG_RECORD:(i + 1) * LOG_RECORD].decode().rstrip()
            head, _, rest = record.partition(" ")
            assert head == f"#{i}", record
            texts.append(rest.partition(" ")[2])
        expected = {f"shell {s} note {n}" for s in range(1, SHELLS + 1) for n in range(1, NOTES + 1)}
        assert sorted(texts) == sorted(expected), texts

    with subtest("a nap round writes every summary"):
        machine.sleep(2)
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

    with subtest("a write without a token is refused, and one with a token accepted"):
        refused = machine.fail("env -u MNEMOSYNE_TOKEN mnem note 'no token' 2>&1")
        assert "MNEMOSYNE_TOKEN" in refused, refused
        refused = machine.fail("MNEMOSYNE_TOKEN=nope mnem note 'wrong token' 2>&1")
        assert "no such token" in refused, refused
        refused = machine.fail("env -u MNEMOSYNE_TOKEN mnem wake 2>&1")
        assert "MNEMOSYNE_TOKEN" in refused, refused
        machine.succeed("mnem note 'with a token'")

    def note_with(cookie: str) -> str:
        """The status of a note sent with the cookie and no token."""
        body = f'{{"text": "from a browser", "date": "2026-12-01", "request": "{uuid.uuid4()}"}}'
        return machine.succeed(
            f"curl -s -o /dev/null -w '%{{http_code}}' -X POST {API}/v1/banks/default/notes "
            f"{JSON} -H 'cookie: {cookie}' -d '{body}'"
        )

    with subtest("signing in sets a cookie that writes and reads the dashboard until signing out"):
        machine.fail(f"""curl -sf -X POST {API}/auth/login {JSON} -d '{{"password": "wrong"}}'""")
        head = machine.succeed(
            f"""curl -sf -D - -o /dev/null -X POST {API}/auth/login {JSON} """
            f"""-d '{{"password": "${password}"}}'"""
        )
        set_cookie = next(h for h in head.splitlines() if h.lower().startswith("set-cookie:"))
        assert "HttpOnly" in set_cookie and "SameSite=Strict" in set_cookie, set_cookie
        cookie = set_cookie.split(":", 1)[1].split(";", 1)[0].strip()
        assert note_with(cookie) == "200"
        assert "from a browser" in machine.succeed("mnem recall browser")
        html = machine.succeed(f"curl -sf {API}/dashboard/banks/default/log -H 'cookie: {cookie}'")
        assert "from a browser" in html, html
        machine.fail(f"curl -sf {API}/dashboard/banks/default/log")
        machine.succeed(f"curl -sf -X POST {API}/auth/logout -H 'cookie: {cookie}'")
        assert note_with(cookie) == "401"

    with subtest("a public server lets anyone read and only a token write"):
        public.succeed("mnem init")
        public.succeed("mnem note 'written with a token'")
        read = public.succeed("env -u MNEMOSYNE_TOKEN mnem wake")
        assert "written with a token" in read, read
        refused = public.fail("env -u MNEMOSYNE_TOKEN mnem note 'anonymous' 2>&1")
        assert "MNEMOSYNE_TOKEN" in refused, refused
        public.fail("env -u MNEMOSYNE_TOKEN mnem export /tmp/anonymous")
        public.succeed("mnem export /tmp/owner")
  '';
}
