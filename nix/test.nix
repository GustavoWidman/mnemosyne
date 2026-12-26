{ self }:
let
  token = "vm-test-token-not-a-secret";
  password = "hunter2";

  # the same server in another access mode, with mnem's token in every shell
  server =
    access: settings:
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
      }
      // settings pkgs;
      environment.systemPackages = [
        mnemosyne
        pkgs.curl
      ];
      environment.variables.MNEMOSYNE_TOKEN = token;
    };
in
{
  name = "mnemosyne";

  nodes.machine = server "password" (_: {
    timeZone = "Pacific/Kiritimati";
  });
  nodes.public = server "public" (pkgs: {
    certificate =
      let
        made = pkgs.runCommand "certificate" { nativeBuildInputs = [ pkgs.openssl ]; } ''
          mkdir $out
          openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 36500 \
            -subj /CN=localhost -addext subjectAltName=DNS:localhost \
            -keyout $out/key.pem -out $out/cert.pem
        '';
      in
      {
        cert = "${made}/cert.pem";
        key = "${made}/key.pem";
      };
  });

  # behind a proxy on loopback, who is whoever curl says it is, and beside a tailscaled that
  # knows one laptop
  nodes.tailnet = {
    imports = [
      (server "tailnet" (_: {
        proxies = [ "127.0.0.1" ];
        publicUrl = "https://memory.example.com";
        mcpUrl = "https://mcp.example.com";
        tailnetUrl = "https://server.tail0000.ts.net:45732";
        tailscaleSocket = "/run/tailscaled-fake/tailscaled.sock";
      }))
      (
        { pkgs, ... }:
        {
          systemd.services.tailscaled-fake = {
            wantedBy = [ "multi-user.target" ];
            before = [ "mnemosyne.service" ];
            serviceConfig = {
              RuntimeDirectory = "tailscaled-fake";
              # anyone may ask tailscaled
              UMask = "0000";
              ExecStart = "${pkgs.python3}/bin/python3 ${pkgs.writeText "tailscaled.py" ''
                import http.server
                import socketserver

                LAPTOP = b'{"Node": {"Name": "laptop.tail0000.ts.net."}}'

                class Whois(http.server.BaseHTTPRequestHandler):
                    def do_GET(self):
                        known = self.path.endswith("whois?addr=100.64.0.1")
                        self.send_response(200 if known else 404)
                        self.end_headers()
                        self.wfile.write(LAPTOP if known else b"")

                    def address_string(self):
                        return "local"

                path = "/run/tailscaled-fake/tailscaled.sock"
                socketserver.ThreadingUnixStreamServer(path, Whois).serve_forever()
              ''}";
            };
          };
        }
      )
    ];
  };

  testScript = { nodes, ... }: ''
    import json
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
    for server in (machine, public, tailnet):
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
        machine.succeed("mnem export /tmp/notes.json")
        memories = json.loads(machine.succeed("cat /tmp/notes.json"))["memories"]
        total = SHELLS * NOTES
        assert [memory[0] for memory in memories] == list(range(total)), memories
        texts = [memory[4] for memory in memories]
        expected = {f"shell {s} note {n}" for s in range(1, SHELLS + 1) for n in range(1, NOTES + 1)}
        assert sorted(texts) == sorted(expected), texts

    with subtest("memories are dated in the server's time zone"):
        there = "TZ=Pacific/Kiritimati date '+%F %H:%M'"
        before = machine.succeed(there).strip()
        assert before[:13] != machine.succeed("date -u '+%F %H'").strip(), before
        saved = re.search(r"Saved as #(\d+)", machine.succeed("mnem note 'what time is it here'"))
        assert saved
        told = machine.succeed(f"mnem zoom {saved.group(1)}")
        times = re.findall(r"\d{4}-\d\d-\d\d \d\d:\d\d", told)
        after = machine.succeed(there).strip()
        assert any(before <= time <= after for time in times), (before, times, after)
        total += 1

    with subtest("an agent hears what another one saved, and not what it saved itself"):
        a, b = ("MNEMOSYNE_SESSION=" + name for name in "ab")
        machine.succeed(f"{a} mnem wake --all", f"{b} mnem wake --all")
        machine.succeed(f"{a} mnem note 'the canary is lab'")
        news = machine.succeed(f"{b} mnem news")
        assert "the canary is lab" in news, news
        assert "the canary is lab" not in machine.succeed(f"{a} mnem news")
        assert "the canary is lab" not in machine.succeed(f"{b} mnem news")
        total += 1

    with subtest("a note saved while the server is down arrives once it is back"):
        machine.succeed("mnem wake --all")
        machine.systemctl("stop mnemosyne.service")
        kept = machine.succeed("mnem note 'written in the dark'")
        assert "kept on this machine" in kept, kept
        stale = machine.succeed("mnem wake --all")
        assert "as this machine last read it" in stale, stale
        machine.systemctl("start mnemosyne.service")
        machine.wait_for_open_port(45732)
        found = machine.succeed("mnem recall dark")
        assert "written in the dark" in found, found
        total += 1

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
        machine.succeed("mnem export --optmem /tmp/optmem")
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
        body = f'{{"texts": ["from a browser"], "request": "{uuid.uuid4()}"}}'
        return machine.succeed(
            f"curl -s -o /dev/null -w '%{{http_code}}' -X POST {API}/v1/banks/default/notes "
            f"{JSON} -H 'cookie: {cookie}' -d '{body}'"
        )

    with subtest("signing in sets a cookie that writes and reads until signing out"):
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
        rows = machine.succeed(f"curl -sf {API}/v1/banks/default/rows -H 'cookie: {cookie}'")
        assert "from a browser" in rows, rows
        machine.fail(f"curl -sf {API}/v1/banks/default/rows")
        machine.succeed(f"curl -sf -X POST {API}/auth/logout -H 'cookie: {cookie}'")
        assert note_with(cookie) == "401"

    with subtest("a public server lets anyone read and only a token write"):
        public.succeed("mnem init")
        public.succeed("mnem note 'written with a token'")
        read = public.succeed("env -u MNEMOSYNE_TOKEN mnem wake")
        assert "written with a token" in read, read
        refused = public.fail("env -u MNEMOSYNE_TOKEN mnem note 'anonymous' 2>&1")
        assert "MNEMOSYNE_TOKEN" in refused, refused

    with subtest("off the tailnet one gets in once the laptop lets it"):
        def call(caller: str, path: str, *more: str) -> str:
            return tailnet.succeed(
                f"curl -sf -H 'x-forwarded-for: {caller}' {' '.join(more)} '{API}{path}'"
            )

        tailnet.wait_for_file("/run/tailscaled-fake/tailscaled.sock")
        laptop, anyone = "100.64.0.1", "100.64.0.1, 203.0.113.7"
        call(laptop, "/v1/banks/default", "-X PUT")
        rows = "/v1/banks/default/rows"
        call(laptop, rows)
        tailnet.fail(f"curl -sf -H 'x-forwarded-for: {anyone}' {API}{rows}")
        tailnet.fail(f"curl -sf {API}{rows}")

        def there(head: str) -> str:
            found = re.search(r"(?mi)^location: https://[^/]+(\S+)", head)
            assert found, head
            return found.group(1)

        def cookie(head: str, name: str) -> str:
            found = re.search(rf"(?mi)^set-cookie: (__Host-{name}=[^;]+); .*Secure", head)
            assert found, head
            return found.group(1)

        entered = call(anyone, "/auth/enter", "-i")
        passed = call(laptop, there(entered), "-i")
        secret = cookie(entered, "mnemosyne_enter")
        back = call(anyone, there(passed), "-i", f"-H 'cookie: {secret}'")
        kept = cookie(back, "mnemosyne_pass")
        call(anyone, rows, f"-H 'cookie: {kept}'")
        assert "laptop" in call(laptop, "/auth/passes")

        tailnet.succeed("systemctl restart mnemosyne.service")
        tailnet.wait_for_open_port(45732)
        call(anyone, rows, f"-H 'cookie: {kept}'")
        modes = tailnet.succeed("stat -c %a /var/lib/private/mnemosyne/*.passes*").split()
        assert modes and set(modes) == {"600"}, modes

        head = tailnet.fail(f"curl -si --fail-with-body -H 'x-forwarded-for: {anyone}' {API}/mcp/default")
        metadata = "https://mcp.example.com/.well-known/oauth-protected-resource/mcp/default"
        assert f'resource_metadata="{metadata}"' in head, head

    with subtest("the dashboard is served to a browser, and its missing files are not"):
        page = public.succeed(f"curl -sf {API}/default")
        found = re.search(r'src="(/_app/immutable/[^"]+[.]js)"', page)
        assert found, page
        script = found.group(1)
        head = public.succeed(f"curl -sf --compressed -D - -o /dev/null {API}{script}")
        assert "immutable" in head and "content-encoding: br" in head, head
        public.fail(f"curl -sf {API}/_app/immutable/gone.js")
        machine.succeed(f"curl -sf {API}/ | grep -q mnemosyne")

    with subtest("it stops at once while a page follows a memory"):
        public.succeed(f"curl -sN {API}/v1/banks/default/live > /tmp/live &")
        public.wait_until_succeeds("grep -q 'written with a token' /tmp/live", timeout=20)
        public.succeed("timeout 10 systemctl stop mnemosyne.service")
        public.succeed("systemctl start mnemosyne.service")
        public.wait_for_open_port(45732)

    with subtest("one port answers https with the certificate, and http"):
        certificate = "${nodes.public.services.mnemosyne.certificate.cert}"
        public.succeed(f"curl -sf --cacert {certificate} https://localhost:45732/healthz")
        public.succeed(f"curl -sf {API}/healthz")
  '';
}
