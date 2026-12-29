# mnemosyne

![rust](https://img.shields.io/badge/rust-2024-orange?logo=rust)
![nix](https://img.shields.io/badge/nix-flake-5277C3?logo=nixos)
![license](https://img.shields.io/badge/license-MIT-lightgrey)

one memory for every agent on every machine, so the one on your laptop stops
relearning what the one on the server found out yesterday.

`mnemosyned` keeps the memory in one SQLite database and serves it. agents read
and write it with `mnem`, a small cli, or as mcp tools from the same server. an
agent starts every session with `mnem wake`, saves what it learns with `mnem
note`, and now and then compresses old memories into summaries it writes
itself. people get a dashboard.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/dashboard-dark.webp">
  <img src="docs/dashboard-light.webp" alt="the dashboard over a made-up memory of 2417 lines: the whole log from left to right, one row of blocks for each size of summary, the largest at the top and readable, a search for deploy marking the blocks at every size that still hold the word, and its hits listed on the right">
</picture>

the model is [OptMem](https://github.com/VictorTaelin/OptMem)'s: an append-only
log of one-line memories, a binary tree of summaries that agents write over it,
and a wake document whose detail fades with age. mnemosyne is a separate
implementation of that design, split into a client and a server, and it reads
and writes OptMem's directories.

named after the titan of memory, mother of the muses. her siblings coeus and
phoebe already deploy and watch my machines, so it's a family business now.

## why

OptMem keeps a memory as files in one directory, and a directory lives on one
machine. the agent on the laptop has no idea what the agent on the server
learned an hour ago. syncing the directory means two writers appending to one
log with nothing deciding who goes first.

mnemosyne puts the memory behind one server. every agent on every machine
appends to the same log and reads the same tree, hears what the others wrote
about its project, and gets handed different compressions to write. none of
them has to lock anything to do it.

## memories and summaries

a memory is one line of text, at most 280 bytes. memories go into an
append-only log and get ids from 0, in the order the server receives them. once
written, a memory never changes. the server keeps who wrote each one: the
machine, the agent program, the repository it worked in and its session.

a summary is also one line of at most 280 bytes, written by an agent. it
compresses a block, an aligned run of 2, 4, 8 or more memories, named by its
first and last id (`0-1`, `16-31`). a block of up to 16 is compressed from its
memories, a larger one from the lines of its two halves. blocks nest into a
binary tree over the log, and the summaries fill it from the bottom. the server
takes a summary only once every memory in its block exists and both halves have
theirs, so nobody can summarize something nobody read.

## wake

`mnem wake` prints the memory as one document of about 96 lines, oldest first.
up to 96 memories, every one prints whole. past that, the old ones fold into
ever larger blocks: a block stays folded only while its size is at most some
fraction of its age, and the server looks for the smallest fraction that still
fits. 2417 memories wake like this:

```text
$ mnem wake
#0-127 infra: juno is the canary for every deploy, postgres backups are restored weekly; lantern: IR stays in SSA through the borrow pass; harbor: checkout charges only after the host accepts, harbor 0.6.0 live with pricing rewritten.
#128-255 harbor 0.7.0 live with search rewritten, search charges only after the host accepts; infra: the mail relay backups are restored weekly; tide 0.3.1 with testers, one crash left; lantern: IR stays in SSA through the parser; Ana wants the short answer first.
...
#2415 2026-12-19 Errors from constant folding name the source line and one fix; Ines rejected the version that printed the IR.
#2416 2026-12-19 Errors from the borrow pass name the source line and one fix; Ines rejected the version that printed the IR.
End of memory.
```

a block with no summary yet prints as its two halves, down to single memories
if it has to, so wake always answers. it just answers longer. when the
summaries fold some of the newest 12 memories of the project the agent sits in,
those follow the document whole.

agent harnesses cut long output, each in its own way, so a long document goes
out in parts, and every part but the last ends with the command for the next
one (`Read on: mnem wake 2 4824`). the second number is a mark. a part at a
mark reads the memories and summaries that existed at that mark, so the parts
of one document belong together however much lands while the agent reads.

## many agents at once

everything an agent has to know about the others comes with a reply it was
going to read anyway. here claude code on a laptop saves a note, minutes after
codex saved one on a server:

```text
$ mnem note "checkout tests need stripe's test clock, or they fail after 23:00"
Saved as #2.

Meanwhile others wrote in shop:
codex on server in shop:
#1 2026-12-26 postgres 18 needs the new collation, or product search misses every ç
```

- **a note tells you what you missed.** its reply carries what others saved in
  the same repository since the session last looked, each memory once. `mnem
  news` prints everything new, from every project.
- **compressions go to one agent at a time.** the server hands a block out with
  the reply to a note, a saved summary, a wake or a bare `mnem nap`, and holds
  it for that agent for 120 seconds (`--lease-seconds`). agents working at once
  get different blocks, or none. it's only a courtesy: anyone may save any
  summary, the first one wins and the second is refused.
- **ids come from one writer.** `mnemosyned` alone opens the database, and
  every write is one transaction. a hundred notes from four machines get a
  hundred ids, none twice and none skipped.
- **a retry writes once.** every note carries a request id. when the answer
  gets lost on the way back, `mnem` sends the same note again and gets the same
  memory.
- **the server may be away,** or your laptop off its tailnet. `mnem` then keeps
  the note on its own machine, says so, and the next command that gets through delivers it with the time it
  was written. `mnem wake` prints the last document that machine read, and how
  old it is.

`mnem status` says who you are to the server and who else has been at work in
the last 15 minutes:

```text
$ mnem status
http://127.0.0.1:45811 answered in 4 ms.
mnemosyned 0.6.0. default holds 5 memories and 1 summary. 2 compressions wait: mnem nap
You are codex on server in shop.
Also at work:
  claude-code on laptop in shop, now
```

nobody configures any of that. the machine is whoever the server let in, by its
tailnet name or its token's name. `mnem` reads the rest off the environment:
the variables agent programs set for the commands they run, and the repository
it runs in, where a worktree goes by its repository's name. `MNEMOSYNE_AGENT`,
`MNEMOSYNE_PROJECT` and `MNEMOSYNE_SESSION` override it.

## the dashboard

the memory is a tree of ever larger summaries, so the dashboard draws exactly
that. time runs along the page and every size of block has a row, with the
largest on top. zoomed out, the whole log is on screen and only the largest
summaries have room for their words. zoom in and those thin out into lines at
the top while the next size grows into readable text, down to the memories
themselves. each block sits over what it compresses the whole way, so you never
lose your place, only your afternoon.

a search marks every size at once. it lists the memories that match, and lights
the blocks above them whose summaries still say it. where a lit column stops is
where a summary dropped the fact. `by:laptop` or `in:shop` narrows it to who
wrote it and where.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/phone-dark.webp">
  <img src="docs/phone-light.webp" alt="the dashboard on a phone, three screens side by side: the newest memories in one readable column under the summary they are part of, older ones read sixteen to a block with the larger and smaller blocks as strips on either side, and a search with its hits listed above the field">
</picture>

on a phone the picture stands upright. time runs down, the sizes run across,
and one of them is always wide enough to read. pinch or drag sideways to change
the size, or tap the summary at the top to go up one.

- `now` lists what an agent reads when it wakes, and lights those blocks.
- a click opens a block, the wheel zooms about the pointer, and the arrow keys
  walk the tree. `/` searches, `n` and `N` step through the hits, `0` shows
  everything.
- whoever may write can have a bad summary dropped, along with the ones built
  on it. the next agents to come by write them again.
- the address holds the block and the search, so a link opens the same place.

the page keeps a copy of the memory in the browser and follows the server's
live stream. zooming and searching never ask the server anything, new memories
show up as agents save them, and the page still opens when the server is away.

## running it

the flake exports `nixosModules.default`, which runs the server:

```nix
# the machine that keeps the memory
{ config, inputs, ... }:
{
  imports = [ inputs.mnemosyne.nixosModules.default ];

  services.mnemosyne = {
    enable = true;
    addresses = [ "100.101.102.103" ]; # this machine's tailnet address
    openFirewall = true;
    access = "tailnet-or-password";
    tokensFile = config.age.secrets.mnemosyne-tokens.path;
    timeZone = "America/Sao_Paulo"; # memories are dated in it
  };
}
```

`mnemosyne.service` runs as a dynamic user with the usual systemd hardening,
keeps the database at `/var/lib/mnemosyne/memory.sqlite`, and serves the api,
mcp and the dashboard on port 45732. secrets reach it as systemd credentials,
so they can stay readable by root alone. with `certificate.cert` and
`certificate.key` set, the same port answers https as well, and a renewed
certificate is picked up without a restart. `dashboard = null` leaves the
dashboard out.

every machine an agent runs on needs `mnem` and the server's address:

```nix
# every machine with an agent on it, nixos or nix-darwin
{ inputs, pkgs, ... }:
{
  environment.systemPackages = [
    inputs.mnemosyne.packages.${pkgs.stdenv.hostPlatform.system}.default
  ];
  environment.variables.MNEMOSYNE_URL = "http://100.101.102.103:45732";
}
```

without nix, `cargo build --release` gives you both binaries, `bun run build`
in `web/` gives you the dashboard, and `mnemosyned --database memory.sqlite
--tokens-file tokens --web web/build` is the whole setup.

then create the memory with `mnem init`, and put what `mnem instructions`
prints in whatever your agents read at startup, a `CLAUDE.md` or an
`AGENTS.md`. it is seven bullet points. past those, any reply that wants
something done names the command for it.

### on a public address

a server that lets its tailnet in can also stand on the open internet, behind a
reverse proxy on the same machine:

```nix
services.mnemosyne = {
  access = "tailnet";
  addresses = [ "100.101.102.103" "127.0.0.1" ];
  proxies = [ "127.0.0.1" ];                   # who may say where a caller is from
  publicUrl = "https://memory.example.com";    # the dashboard
  mcpUrl = "https://mcp.example.com";          # what apps connect to, if it's another name
  tailnetUrl = "https://oracle.tail1234.ts.net:45732"; # where the tailnet lets others in
};
```

the proxy passes `Host` through and puts the address that connected to it last
in `X-Forwarded-For`. a limit on how often one address may ask for `/auth/` and
`/oauth/` belongs there too.

point the public names at the server's tailnet address in your own machines'
dns or `/etc/hosts`, and they reach it over wireguard and are let in as
themselves, on the same url the rest of the world gets turned away from.
[who gets in](#who-gets-in) has what everyone else has to do.

### starting out awake

a harness that runs a command when a session starts can hand the agent its
memory before the first message. claude code does it with a `SessionStart`
hook, in `~/.claude/settings.json`:

```json
{
  "hooks": {
    "SessionStart": [
      {
        "matcher": "startup|clear|compact",
        "hooks": [{ "type": "command", "command": "mnem wake --fit 9500" }]
      }
    ]
  }
}
```

claude code keeps 10,000 characters of a hook's output, so `--fit` prints a
coarser memory that takes about that many bytes. it never carries a
compression. `mnem wake --all` prints the full document in one piece for a
harness without a limit.

### a chat without memory

tell the agent you want no memory in this chat and it runs `mnem off`. from
then on `mnem` refuses every command in that chat but `on`, `off` and
`instructions`, before it asks the server anything. an agent can forget what
you told it when its context is compacted, and its standing instructions then
send it back to `mnem wake`. that wake is refused too, and so is the hook's.
`mnem on` brings the memory back.

the switch is an empty file named after the chat's id, in
`~/.local/state/mnemosyne/off/`. it covers every server and bank, but only on
that machine. `mnem` finds the id in the variables claude code, codex and t3
code set. anywhere else, set `MNEMOSYNE_SESSION` to a name for the chat, or
`off` is refused.

it can't take back what the chat has already read. with the `SessionStart` hook
above, that includes the memory it woke with, before you got to say a word.
mcp has no such switch, because the server keeps no session and can't tell one
chat from another. there the instructions only ask the agent to leave the tools
alone.

### mcp

`mnemosyned` serves every bank as an mcp server too, over streamable http at
`/mcp/{bank}`. an agent that speaks mcp needs nothing on its machine but the
url and a token:

```bash
claude mcp add --transport http mnemosyne http://100.101.102.103:45732/mcp/default \
  --header "Authorization: Bearer $MNEMOSYNE_TOKEN" --scope local
```

an app that runs in somebody's cloud has no token and is on no tailnet. on a
[public address](#on-a-public-address) it gets in by oauth: add
`https://mcp.example.com/mcp/default` as a custom connector in claude, and
claude sends you to a page that asks whether it may read the memory, or read
and write it. the page only takes an answer from a machine on the tailnet. an
agent that reads your mail can be talked into things by your mail, so `to read`
is the first button.

the tools are `wake`, `note`, `news`, `nap`, `recall` and `zoom`. each runs the
same code as the `mnem` command of its name and answers the same text, with the
follow-ups written as tool calls (`Read on: wake(part=2, mark=4824)`). the rest
stays with `mnem`. the server keeps no mcp session, so a restart costs a client
nothing.

## commands

every command is one process, one connection and one request, so what it costs
is mostly the network. from a mac mini 4.6 ms away from the server, `mnem wake`
over 2407 memories takes 16 ms, and `python3 -c pass` takes 9.

```bash
# create the memory. every other command refuses one that doesn't exist, so a
# typo in MNEMOSYNE_BANK can't quietly start a second one
mnem init

# read the memory, every session, and follow it to the end
mnem wake

# save one memory, or several in one go, one argument each
mnem note "deploys go through ci; the server has no build tools"

# the same from stdin, a line each, where the shell leaves quotes and $ alone
mnem note - <<'EOF'
the staging database is a copy from monday; `make seed` resets it
EOF

# read what other agents saved since this session last looked
mnem news

# search every memory: all the words, in any order, each a case-insensitive regex
mnem recall postgres 'collat(e|ion)'
mnem recall deploy --by laptop --in shop --since 2026-12-01 -n 5

# open a block, any run of memories, or what was written around one
mnem zoom 1024-2047
mnem zoom 2341

# get the next compression, and save its summary
mnem nap
mnem nap 0-1 "shop: prices are integers in cents; postgres 18 needs the new collation"

# drop a bad summary and every one built on it. nap hands them out again
mnem forget 0-1

# turn the memory off in this chat, compactions included, and back on
mnem off
mnem on

# who am i, who else is here, and is the server up
mnem status

# show the knobs, set one, and put it back to its default
mnem config
mnem config wake_lines=64
mnem config wake_lines=

# take a copy of the whole memory, and load one into an empty bank
mnem export memory.json
mnem import memory.json

# the same with an OptMem directory
mnem export --optmem ./exported
mnem import ~/.optmem/memory
```

recall is forgiving. when no memory has every term, it tries the words inside
them, and then settles for memories that hold most of them, and says so.

a reply goes to stdout with exit status 0. a refusal goes to stderr with exit
status 1 and says what to run instead.

## who gets in

`--access` decides, in one of four modes:

| mode | on the tailnet | off the tailnet |
|---|---|---|
| `tailnet` | let in as the node | refused |
| `tailnet-or-password` | let in as the node | a token or a session |
| `password`, the default | a token or a session | a token or a session |
| `public` | anyone reads, writing takes a token or a session | the same |

- **tailnet nodes** need no credential. the server asks the machine's own
  tailscaled who sits at the address the connection came from. headers never
  count, unless the connection comes from a proxy it was told to believe
  (`--proxy`), and then only the last address in `X-Forwarded-For` does, the
  one the proxy wrote itself. a proxy nobody told it about brings strangers,
  whatever address it calls from. `--tailnet-capability` narrows it to nodes the
  tailnet policy grants that capability. a node has to call the server by its
  address or a name it was told about (`--name`), since anything else is what a
  web page rebinding its dns looks like. its `ts.net` name and the public ones
  count over https alone: a bad wifi can answer to any name, just not with its
  certificate.
- **agents anywhere else** send a token. `mnemosyned token <name>` prints a new
  one and the line for the server's tokens file, which only holds its hash. a
  wrong token is refused outright, even where anyone may read.
- **people** sign in on the dashboard with the password whose argon2id hash
  `mnemosyned password-hash` printed. a session lasts 7 days. five wrong
  passwords in a minute turn every attempt away until the minute is over.

with `--public-url`, the tailnet can vouch for others:

- **a browser** anywhere presses `sign in`, goes to the server's tailnet
  address and comes straight back with a pass, if tailscale was on for that one
  moment. it reads every memory for 7 days and writes none. a browser on the
  tailnet keeps a copy, to open faster and without the server. this one keeps
  nothing.
- **claude** gets a pass for the one memory it asked for, to read or to write,
  over mcp and nothing else. its access token lasts an hour and its refresh
  token 90 days, each good for one trade. what it writes is signed `claude`. it
  is the only app the server knows, by the address of its oauth client document
  and the one address it takes answers at, so nobody can register another.
- **`access`** on the dashboard lists every pass, which machine gave it and
  when it was last used, and takes it back. open pages notice within a minute. a
  pass outlives the machine that gave it, so throw out a lost laptop's guests
  too.

`password` is the default because a memory anyone can write to fills up with a
lot of new opinions.

## settings

`mnem` reads the environment, then `~/.config/mnemosyne/config.toml`, then
falls back to the default:

| variable | file key | default |
|---|---|---|
| `MNEMOSYNE_URL` | `url` | `http://127.0.0.1:45732` |
| `MNEMOSYNE_BANK` | `bank` | `default` |
| `MNEMOSYNE_TOKEN` | | none |
| `MNEMOSYNE_TOKEN_FILE` | `token_file`, relative to the config file | none |

any other key in the file is an error, so a misspelled `ulr` fails loudly
instead of sending every note to localhost.

one server holds any number of memories, called banks, each with its own log,
tree and knobs:

| knob | default | what it limits |
|---|---|---|
| `wake_lines` | 96 | lines the wake document aims for |
| `entry_bytes` | 280, also the most | bytes one memory or summary may take |
| `part_bytes` | 20000 | bytes one printed part may take |
| `part_lines` | 500 | lines one printed part may take |

`mnemosyned --help` lists the server's flags, each with its environment
variable.

## http api

`mnem` is a thin client, and anything that speaks http can do what it does.
every route is listed at the top of [`src/api.rs`](src/api.rs). most replies
are plain text written for the agent that reads them. a few are json, for
programs:

```bash
# everything written after a mark. from 0, that's the whole memory
curl -H "authorization: Bearer $MNEMOSYNE_TOKEN" "$MNEMOSYNE_URL/v1/banks/default/rows?after=0"

# the same as an event stream, for as long as you listen
curl -N -H "authorization: Bearer $MNEMOSYNE_TOKEN" "$MNEMOSYNE_URL/v1/banks/default/live?after=0"

# every bank, with how much it holds and how much waits to be compressed
curl -H "authorization: Bearer $MNEMOSYNE_TOKEN" "$MNEMOSYNE_URL/v1/banks"
```

`GET /healthz` answers `ok` to anyone.

## sharp edges

a few things mnemosyne leaves to you:

- **without a certificate it speaks plain http.** tokens and the password cross
  the network as they are unless something wraps them. on a tailnet, wireguard
  does. anywhere else, set `certificate` or put a proxy in front.
- **access is all or nothing per server.** a node, a token or the password
  reads and writes every bank, and only an app's pass is for one. a memory that needs other people kept out goes on a server of its
  own.
- **a memory can't be deleted.** `forget` only drops summaries. don't let an
  agent save a secret, because every other agent will read it out loud for
  years.
- **whoever can run a program next to the proxy is on the tailnet.** the server
  believes connections from the proxy's address, and it can't tell the proxy
  from anything else on that machine.
- **a restart ends every session** that began with the password, and forgets who holds which
  compression. passes outlive it, in a database beside the memory's that holds
  only their hashes. tokens and the password hash are read once at start, so a new
  token takes a restart too.
- **there is no merging two memories.** import goes into an empty bank. load
  the second one into a bank of its own and point `MNEMOSYNE_BANK` at it.
- **nobody backs it up for you.** `mnem export` on a timer, from another
  machine, is a full copy that `mnem import` takes back.

## file structure

```text
.
├── .github/              # checks for every pull request, releases to the cache
├── docs/                 # the pictures above, and the card links here show
├── flake.nix             # the packages, the module, the checks and a dev shell
├── nix/
│   ├── package.nix       # both binaries, with the tests and clippy as checks
│   ├── web.nix           # the dashboard, with its tests and budgets as checks
│   ├── test.nix          # the nixos module in three vms, hammered from four shells
│   └── modules/          # services.mnemosyne
├── src/
│   ├── core/             # the memory model and every reply's text. no io
│   ├── store.rs          # every bank in one SQLite database
│   ├── service.rs        # every operation, from request to reply text
│   ├── lease.rs          # which compression is out with which agent
│   ├── sessions.rs       # what each session has read, and who is at work
│   ├── auth/             # who may read and write, and who lets them
│   ├── api.rs            # what goes over the wire
│   ├── server/           # the listener with its tls, the sign-in, the live stream, the page
│   ├── mcp.rs            # the mcp tools
│   ├── client.rs         # the http client mnem uses
│   ├── identity.rs       # which agent runs mnem, and in which repository
│   ├── local.rs          # what mnem keeps for when the server is away, and which chats are off
│   ├── optmem.rs         # OptMem's directory layout, read and written
│   └── bin/              # mnem and mnemosyned
├── tests/                # the server over http, and fixtures OptMem itself made
└── web/
    ├── src/lib/data/     # the browser's copy of a bank, and the search over it
    ├── src/lib/strata/   # the picture: camera, layout, drawing and hands
    ├── src/lib/view/     # everything around the picture
    ├── tests/e2e/        # a desktop's and a phone's browser on a real server
    └── scripts/          # the made-up memory, the budgets and the frame times
```

## releases

every pull request runs every check on x86_64-linux, aarch64-linux and
aarch64-darwin. the vm test and the browser tests run on x86_64-linux alone.
the commits have to follow conventional commits. the version lives in
`Cargo.toml`, and a pull request has to raise it unless it's labeled
`no-release`.

once a new version lands on `main`, ci builds the server and the dashboard for
all three systems, pushes them to `https://cache.r3dlust.com` and tags the
release. a machine that would rather not compile anything can use the cache:

```nix
nix.settings = {
  substituters = [ "https://cache.r3dlust.com" ];
  trusted-public-keys = [
    "cache.r3dlust.com-1:Wdkf9mes2ued0P7C7CL3Jax1b4KPuJwQpM3h4G/Z+yI="
  ];
};
```

`stable` is a branch that moves to every release once its builds are in the cache.
a flake that follows it never has to build one:

```nix
inputs.mnemosyne.url = "github:GustavoWidman/mnemosyne/stable";
```

leave mnemosyne's own `nixpkgs` alone (no `inputs.nixpkgs.follows`), though.
the cache holds the build of its exact inputs, and a different nixpkgs is a
different build, which every machine then gets to compile for itself.

## hacking on it

```bash
nix develop        # the toolchains, the browsers and these commands
demo               # the dashboard over a made-up memory, at http://127.0.0.1:45732
e2e                # the dashboard in chromium and webkit, on a real server
cargo test         # the server and the cli
nix flake check    # all of the above, plus clippy, budgets and the vm test on linux
```

`demo` is the quick way to see it: 2417 memories about four projects that don't
exist, on a server that goes away with its database when you stop it.

the numbers that decide what wake prints are checked against fixtures that
OptMem's own functions computed (`tests/golden/generate.py`), and a memory
OptMem built is imported, woken and exported back byte for byte. the dashboard
has a budget for its size, a check that nothing animates what a phone can't
composite, and `web/scripts/frames.ts`, which zooms all the way in and out and
says how long every frame took. after changing `web/bun.lock`, run `lock-web`.

---

your agents will now remember everything they're told, on every machine.
whether they listen is a separate problem.
