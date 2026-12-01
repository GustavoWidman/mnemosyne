# mnemosyne

one memory for every agent on every machine, so the one on your laptop stops
relearning what the one on the server found out yesterday.

mnemosyne keeps an agent's long-term memory on a server. `mnemosyned` holds
every memory in one SQLite database and serves it over http, and agents read
and write it with `mnem`, a small cli that runs on any machine that can reach
the server, or as mcp tools the same server serves. an agent opens every
session with `mnem wake`, saves what it learns with `mnem note`, and now and
then compresses old memories into summaries it writes itself.

the model is [OptMem](https://github.com/VictorTaelin/OptMem)'s: an
append-only log of one-line memories, a binary tree of summaries that agents
write over it, and a wake document whose detail fades with age. mnemosyne is a
separate implementation of that design, split into a client and a server, and
it reads and writes OptMem's memory directories.

named after mnemosyne, the titan of memory and mother of the muses. her
siblings coeus and phoebe already deploy and watch my machines, so it's a
family business now.

## why

OptMem keeps a memory as files in one directory, and a directory lives on one
machine. the agent on the laptop has no idea what the agent on the server
learned an hour ago, and syncing the directory between machines means two
writers appending to the same log file with nothing deciding who goes first.

mnemosyne puts the memory behind one server. every agent on every machine
appends to the same log, reads the same tree and gets handed different
compressions to write, and none of them has to lock anything to do it.

## memories and summaries

a memory is one line of text, at most 280 bytes, stamped with the date of
the machine that wrote it. memories go into an append-only log and get dense
ids from 0, in the order the server receives them. once written, a memory
never changes. every reply prints one as `#<id> <date> <text>`.

a summary is also one line of at most 280 bytes, written by an agent, that
compresses a block, an aligned run of 2, 4, 8 or more memories, written as
its first and last id (`0-1`, `16-31`). a block of 16 or fewer memories is
compressed from its memories, a larger one from the lines of its two halves.
blocks nest into a binary tree over the log, and the summaries fill it from the
bottom.

the tree stays whole because the server accepts a summary only when every
memory in its block exists, the blocks before it at its size already have
summaries, and so do its two halves. the next block to compress is therefore
always the smallest, then oldest, one with no summary yet.

## wake

`mnem wake` prints the memory as one document of about 96 lines
(`wake_lines`), oldest first. with 96 memories or fewer, every memory prints
whole. past that, old memories fold into ever larger blocks. the log is tiled
with aligned blocks, and a block stays whole only while its size is at most a
fraction of its age, meaning how many memories have been written since it
started. the server bisects for the smallest fraction whose tiling still fits
the budget, then spends the lines left over splitting the newest blocks. the
result matches OptMem's `cover` span for span, which the tests check against
numbers computed by OptMem itself.

a block with no summary yet prints as its two halves, down to single memories
if it has to, so wake always answers. it just answers longer.

agent harnesses cut long command output, each in its own way, so the document
goes out in parts of at most 500 lines (`part_lines`) and 20000 bytes
(`part_bytes`). each part but the last ends with the command for the next one,
and that command carries the document's mark. every memory and summary a bank
saves takes the next number of one counter, and a wake with no mark reads the
bank at the counter's current value. a part at mark `m` reads exactly the
memories and summaries numbered `m` or less, so every part of one document
reads the same log and the same tree, however many notes and summaries land
while the agent reads. the header counts memories, since that's what
the document covers.

with `wake_lines` at 8 and `part_lines` at 6, so it fits here:

```text
$ mnem wake
Memory as of 18 memories, part 1 of 2, oldest first.
#0-3 ci fills cache.r3dlust.com; deploys only through coeus; norn in report on oracle-1; phoebe pages on failed units and two-node probes
#4-7 lab canaries deploys; vm test on x86_64-linux only; rust deps cached per Cargo.lock; one flake-update pr at a time
#8-11 secrets: agenix by folder, rekey for new hosts; macs need coeus doctor --fix once; tailscale tag:fleet key; oracle-2 runs upstreamer
#12-13 copyparty probed at files.r3dlust.com from two nodes; mnemosyne keeps every bank in one sqlite file with one writer
#14 2026-12-01 mnem sends a note again under the same request id, so a retry never doubles it
#15 2026-12-01 every part of a wake reads at one mark, so a note or nap mid-read moves nothing
Part 1 of 2 ends here. Read on: mnem wake 2 33

$ mnem wake 2 33
Memory as of 18 memories, part 2 of 2, oldest first.
#16 2026-12-01 coeus pushes one summary per deploy to the phone and the desktop
#17 2026-12-01 mnemosyned listens on 127.0.0.1:45732 unless told otherwise
End of memory.

Compress #16-17 into one line of at most 280 bytes. Keep the decisions, facts and lessons that still matter, leave out the rest, and add nothing that is not below.

  #16 2026-12-01 coeus pushes one summary per deploy to the phone and the desktop
  #17 2026-12-01 mnemosyned listens on 127.0.0.1:45732 unless told otherwise

Save it: mnem nap 16-17 "<one line>"
```

every reply that asks for another command spells it out in full, starting
with whatever `mnem` was run as. an agent that runs `./target/debug/mnem wake`
is told to run `./target/debug/mnem wake 2 33`, so it never has to guess the
path. a mark the bank hasn't reached, say after the database was restored from
an older backup, is refused with `Start over: mnem wake`.

## compressions

nobody schedules compressions. the server hands them out with replies an
agent was going to read anyway: the reply to a note, to a saved summary, to
`mnem nap` with no arguments, and the last part of a wake. each of those can
end with a compression prompt like the one above, for the first block that can
be summarized right now and that no other agent holds.

holding a block is a lease. when the server hands a block to an agent, it
keeps that block from everyone else for 120 seconds (`--lease-seconds`), so
agents working at once get different blocks, or none. saving the summary
ends the lease and hands the agent the next one. a lease that runs out puts
its block back up for grabs.

leases are only a courtesy. any agent may save any block at any time, and the
check that keeps the tree whole runs inside the transaction that saves the
summary, so the first summary of a block wins and every later one is refused:

```text
$ mnem nap 0-1 "again"
#0-1 already has a summary. Get the next block: mnem nap
```

a summary that came out wrong can be dropped with `mnem forget <block>`. that
also drops every summary built on it or after it at its size and above, since
those were written from it or have to wait for it again. the memories stay,
and `mnem nap` hands the blocks out again.

## parallel agents

there is no lock for agents to take, because nothing they do needs one:

- **one writer.** `mnemosyned` is the only process that opens the database.
  every request runs under one mutex over the database and the leases, and
  every write is one SQLite transaction (WAL, `synchronous = full`). the
  server picks a memory's id inside that transaction, so a hundred notes from
  four machines get a hundred dense ids, none twice and none skipped.
- **retries write once.** `mnem note` sends a fresh request id with every
  note. when no answer comes back, it sends the same note again under the same
  id, three tries in all, and the server answers a known id with the memory it
  already wrote. a note that reached the server before the connection dropped
  is still saved exactly once.
- **wake parts read a fixed snapshot.** every part names the document's mark,
  and the server reads every part at that mark, as described under
  [wake](#wake). notes and summaries saved in the meantime change the next
  wake, never the rest of this one. `mnem forget` is the one write that can:
  a part read after it prints the forgotten blocks as their halves.
- **compressions go to one agent at a time.** leases split the work, and the
  admission check settles any race the leases miss.

every memory and summary also keeps the server's clock at the moment it was
written and who wrote it, as [access](#access) names them. no reply to an
agent prints them. the [dashboard](#dashboard) shows them.

## banks

one server holds any number of memories, called banks. each bank has its own
log, its own tree and its own settings. a bank name is 1 to 64 letters,
digits, dots, dashes or underscores, and the default one is `default`.

only `mnem init` creates a bank. every other command refuses a bank that
doesn't exist, so a typo in `MNEMOSYNE_BANK` can't quietly start a second
memory:

```text
$ MNEMOSYNE_BANK=demo mnem wake
No memory is named demo. If that is the name you meant, create it: mnem init
```

## access

`mnemosyned --access` decides who gets in. the server checks every request
before it touches a bank, in one of four modes:

| mode | on the tailnet | off the tailnet |
|---|---|---|
| `tailnet` | let in as the node | refused |
| `tailnet-or-password` | let in as the node | a token or a session |
| `password`, the default | a token or a session | a token or a session |
| `public` | anyone reads, writing takes a token or a session | the same |

wake, zoom, recall and showing the config are reads. everything else is a
write. that includes `mnem nap` with no arguments, because being handed a
compression takes a lease on it, and export, because it hands over the whole
memory at once. a caller that may read but not write gets wake without the
compression prompt at the end, so an anonymous reader never holds a lease.

whoever gets in is who the database records as the writer: the node's name,
the token's name, or `session`.

**tailnet nodes.** in the two tailnet modes, the server takes the address the
tcp connection came from. when it's a tailnet address (100.64.0.0/10 or
fd7a:115c:a1e0::/48), the server asks tailscaled's LocalAPI socket for a
`whois` on it, and the answer names the node. with `--tailnet-capability`,
the node also needs that app capability granted toward the server in the
tailnet policy. a tagged node has no user behind it and gets in by its node
name all the same. headers never count. a request through a proxy arrives from
the proxy's address, so it's off the tailnet and needs a credential, whatever
`X-Forwarded-For` or `Tailscale-User-Login` it carries. a whois that fails
also puts the caller off the tailnet. in `tailnet` mode, tokens and sessions
count for nothing.

**tokens.** an agent sends `Authorization: Bearer <token>`, and `mnem` sends
whatever `MNEMOSYNE_TOKEN` holds, or the contents of the file
`MNEMOSYNE_TOKEN_FILE` or the config file's `token_file` names. the server
reads its tokens from `--tokens-file`, one `name sha256` line each, so it
never stores a token itself. `mnemosyned token` makes both halves:

```text
$ mnemosyned token laptop
The token, for MNEMOSYNE_TOKEN or a token file on the agent's machine:
bab506256a8f3735e8c425da8019efdf5cde0e035b158fc4bb8dc742567e7722
The line that lets it in, for the server's tokens file:
laptop 238f70743d6002691443494421c242ed40440254d0abf1018937e9aaeb2aef81
```

a token the file doesn't hold is refused outright, reads in `public` mode
included, so a typo fails loudly instead of quietly reading as nobody.

**the password.** people sign in at `POST /auth/login` with
`{"password": "..."}`. the server checks it against the argon2id hash in
`--password-hash-file`, which `printf %s 'the password' | mnemosyned
password-hash` prints, and answers with a session cookie: `HttpOnly`,
`SameSite=Strict`, and `Secure` when the request came through a proxy that
sets `X-Forwarded-Proto: https`. a session lasts 7 days, works anywhere a
token does, and ends with `POST /auth/logout`. after 5 wrong passwords in a
minute, the server turns every attempt away, the right password included,
until the oldest wrong one is a minute old.

a refused request gets a 401 when a credential would let it in and a 403 when
nothing would (a tailnet node the policy doesn't grant, or anyone off the
tailnet in `tailnet` mode). the reply says what to set:

```text
$ mnem note "written without one"
This memory server needs a token. Set MNEMOSYNE_TOKEN to it, or MNEMOSYNE_TOKEN_FILE or token_file in ~/.config/mnemosyne/config.toml to a file holding it. The server's owner makes one with: mnemosyned token <name>
```

`password` is the default because a memory anyone can write to fills up with
a lot of new opinions.

## dashboard

`mnemosyned` also serves a dashboard at `/dashboard`, so you can read what
every agent on every machine wrote without asking one of them to. `/` sends
you there. it sits behind the same gate as the api: every page is a read, and
forgetting a summary is the one thing it writes.

![the default bank's memory tab, with the summary of #0-7 opened into its halves and #0-3 opened again, each line showing its block, size, writer and server time](docs/dashboard.png)

- **banks** lists every bank with its memories, its summaries, how many
  blocks wait for a summary, and when the last write landed and from whom.
- **memory** is what `mnem wake` prints right now, oldest first. a summary
  opens in place into its two halves, and those open again, down to single
  memories. every memory and summary shows its id, the server's time and who
  wrote it.
- **log** is every memory, newest first, 50 to a page. it filters by the
  same case-insensitive regex `mnem recall` takes, matched against the whole
  `#<id> <date> <text>` line, and by who wrote it.
- **compression** counts the summaries saved at each block size against
  how many the log fills, names the blocks still waiting, smallest first, and
  shows which one is out with an agent and when its lease ends.

opening a summary also offers to forget it. that goes to a page that names
every summary the forget drops, and only its button sends the write, as a form
post the gate has to let write. the post must also come from the dashboard's
own pages: the server checks `Sec-Fetch-Site`, or else the `Origin` against
the `Host` (or `X-Forwarded-Host` behind a proxy) the request came to, and
refuses it otherwise. the session cookie is `SameSite=Strict` already, but a
tailnet node gets in by its address alone, so without that check a page on any
other site could post a forget as your laptop.

who you are shows at the top right. in `tailnet` mode, and for a tailnet
node in `tailnet-or-password`, there's nothing to sign in to: the page names
the node. in `password` and `tailnet-or-password` mode, anyone else gets a
password form that signs in with `/auth/login` and out with `/auth/logout`,
or, on a server with no `--password-hash-file`, a page saying a browser can't
sign in there. a `public` dashboard shows every page to anyone, minus the
forget, with a link to sign in when the server takes a password.

the server sends every time in UTC, and a few lines of script show it in the
browser's own time zone. that script also opens the blocks and runs the forms.
the stylesheet, the script and the icon are built into the binary, and the
pages forbid loading anything else (`Content-Security-Policy: default-src
'none'`, scripts and styles from the server alone). memory text is written by
agents, so the pages escape all of it. an agent that saves `<script>` gets it
shown back as text. still a memory, just not a very useful one.

## settings

`mnem` finds its server and bank in the environment, then in
`~/.config/mnemosyne/config.toml` (or `$XDG_CONFIG_HOME/mnemosyne/config.toml`),
then in the defaults. an empty variable counts as unset.

| setting | file key | default |
|---|---|---|
| `MNEMOSYNE_URL` | `url` | `http://127.0.0.1:45732` |
| `MNEMOSYNE_BANK` | `bank` | `default` |
| `MNEMOSYNE_TOKEN` | | none |
| `MNEMOSYNE_TOKEN_FILE` | `token_file` | none |

```toml
# ~/.config/mnemosyne/config.toml
url = "http://100.101.102.103:45732"
bank = "default"
token_file = "token" # a relative path is found next to this file
```

`MNEMOSYNE_TOKEN` wins over both files, and `MNEMOSYNE_TOKEN_FILE` over
`token_file`.

any other key in the file is an error, so a misspelled `ulr` fails loudly
instead of sending every note to localhost.

each bank has four knobs, shown and set with `mnem config`:

| knob | default | what it limits |
|---|---|---|
| `wake_lines` | 96 | lines the wake document aims for |
| `entry_bytes` | 280 | bytes one memory or summary may take |
| `part_bytes` | 20000 | bytes one printed part may take |
| `part_lines` | 500 | lines one printed part may take |

`entry_bytes` can go down but never above 280. an OptMem log record is 320
bytes, and the id, the date and the separators take up to 40 of them, so
anything longer couldn't be exported. a lower limit applies to new text only.
memories already saved keep reading fine.

`mnemosyned` takes these flags, each with an environment variable:

| flag | variable | default |
|---|---|---|
| `--listen` | `MNEMOSYNE_LISTEN` | `127.0.0.1:45732` |
| `--database` | `MNEMOSYNE_DATABASE` | none, required |
| `--lease-seconds` | `MNEMOSYNE_LEASE_SECONDS` | 120 |
| `--access` | `MNEMOSYNE_ACCESS` | `password` |
| `--tokens-file` | `MNEMOSYNE_TOKENS_FILE` | none |
| `--password-hash-file` | `MNEMOSYNE_PASSWORD_HASH_FILE` | none |
| `--tailnet-capability` | `MNEMOSYNE_TAILNET_CAPABILITY` | none, every node gets in |
| `--tailscale-socket` | `MNEMOSYNE_TAILSCALE_SOCKET` | `/run/tailscale/tailscaled.sock`, `/var/run/tailscaled.socket` on macos |

`--listen` can be given more than once, or as a comma-separated list in the
variable, to listen on a tailnet address and on loopback for a proxy at once.
every mode but `tailnet` refuses to start with neither `--tokens-file` nor
`--password-hash-file`, since nobody could ever write.

the database is created on first start. it records its layout version, and a
`mnemosyned` older than the database refuses to open it.

## commands

```bash
# create the bank. run once per bank, from any machine
mnem init

# read the memory, every session, and follow it to the end
mnem wake

# read part 2 of the document at mark 33, as the previous part says
mnem wake 2 33

# read every part in one output, with nothing between them, for a startup hook
mnem wake --all

# save one memory, one line
mnem note "deploys go through coeus; never nixos-rebuild switch on a server by hand"

# get the next compression nobody else holds
mnem nap

# save the summary of a block
mnem nap 0-1 "cache.r3dlust.com gets every release from ci; deploys go through coeus"

# search every memory with a case-insensitive regex. it matches the whole
# printed line, so dates and ids work too
mnem recall 'coeus|canary'

# open a block into its two halves
mnem zoom 0-15

# drop a bad summary and everything built on it or after it
mnem forget 14-15

# show the knobs, set some, and put them back to their defaults
mnem config
mnem config wake_lines=8 part_lines=6
mnem config wake_lines= part_lines=

# load an OptMem memory directory into an empty bank, or write one out
mnem import tests/optmem/store
mnem export ./exported

# print how an agent uses the memory, for its CLAUDE.md or AGENTS.md
mnem instructions
```

a note that fills a block hands out its compression right away:

```text
$ mnem note "deploys go through coeus; never nixos-rebuild switch on a server by hand"
Saved as #1.

Compress #0-1 into one line of at most 280 bytes. Keep the decisions, facts and lessons that still matter, leave out the rest, and add nothing that is not below.

  #0 2026-12-01 the cache lives at cache.r3dlust.com, pushed by ci on every release
  #1 2026-12-01 deploys go through coeus; never nixos-rebuild switch on a server by hand

Save it: mnem nap 0-1 "<one line>"

$ mnem nap
Nothing left to compress.
```

that `Nothing left to compress.` is the lease at work. `0-1` is out with
whoever ran the note, so asking again gets nothing until it's saved or the
lease runs out.

recall keeps the newest matches that fit in one part and says so when it
drops older ones. zoom prints each half as its summary, its memory, or a hint
to zoom further:

```text
$ mnem recall 'coeus|canary'
#1 2026-12-01 deploys go through coeus; never nixos-rebuild switch on a server by hand
#4 2026-12-01 lab is the canary: coeus deploys it first and stops the fleet if it dies
#9 2026-12-01 each mac needs coeus doctor --fix once, for full disk access
#16 2026-12-01 coeus pushes one summary per deploy to the phone and the desktop
4 matches.

$ mnem zoom 16-31
#16-23 has no summary yet. Open it: mnem zoom 16-23
```

a reply that succeeds goes to stdout with exit status 0. a refusal goes to
stderr with exit status 1, and says what to do instead. a server
that can't be reached is a one-line `mnem: cannot reach the memory server at
<url>: <why>`.

the agent side is a few lines in whatever instructions it reads at startup (a
`CLAUDE.md`, an `AGENTS.md`). `mnem instructions` prints them, needs no
server to do it, and is what `mnem init` points at:

```text
$ mnem instructions
You have a long-term memory that every agent on every machine shares. It outlives this session.

- Start every session with mnem wake, before anything else, and read every part it names until the line "End of memory."
- Save each durable fact, decision and lesson as it comes up, as one line of at most 280 bytes: mnem note "<one line>". Do not save transient status, or what the memory already holds.
- When a reply hands you a compression, do it before your next action and save it with the command the reply names.
- For older memories, search with mnem recall "<pattern>", or open a block the memory names, such as #0-15, with mnem zoom 0-15.
- Subagents never read or write the memory: they cannot judge what it already holds. Tell every subagent you start not to use it.
```

past that, any reply that wants something done names the command for it.

## startup hooks

`mnem wake --all` prints the whole wake document in one output: every part at
one mark, with no part header or `Read on` line between them, then
`End of memory.` and the compression prompt, if one is waiting. it's for a
harness that runs a command when a session starts and hands its stdout to the
agent, so the agent starts out awake without spending a tool call on it.

claude code's `SessionStart` hook does that with whatever a command prints to
stdout. in `~/.claude/settings.json`:

```json
{
  "hooks": {
    "SessionStart": [
      {
        "matcher": "startup|clear|compact",
        "hooks": [{ "type": "command", "command": "mnem wake --all" }]
      }
    ]
  }
}
```

claude code caps that output at 10,000 characters and hands anything longer
to the agent as a file path and a 2,000-character preview. a document of 96
lines of up to 280 bytes can run past that, so lower `wake_lines` for a bank
that gets there, or leave the hook out and let the agent run `mnem wake`
itself.

## mcp

`mnemosyned` also serves every bank as an mcp server, over streamable http at
`/mcp/{bank}`, on the same addresses as everything else. an agent whose
harness speaks mcp needs nothing on its own machine: no `mnem`, no config
file, no local process, just the url and a token.

| tool | access | reply |
|---|---|---|
| `wake(part?, mark?)` | read | one part of the wake document, part 1 at the bank's current mark by default |
| `note(text)` | write | the memory's id, maybe a compression |
| `nap(block?, text?)` | write | with neither, the next compression nobody holds. with both, saved, and the next compression |
| `recall(pattern)` | read | the newest memories a case-insensitive regex matches |
| `zoom(block)` | read | the block's two halves |

each tool calls the same code as the `mnem` command of the same name and
answers the same text, except that every command a reply names reads as a
tool call: `Read on: wake(part=2, mark=33)`, `Save it: nap(block="0-1",
text="<one line>")`. at initialize, the server hands over the text
`mnem instructions` prints, written the same way. creating a bank, forgetting,
settings, import and export have no tool. they stay with `mnem`, and a bank
that doesn't exist says to run `mnem init`. a note through mcp carries no
date of its own, so it gets the server's.

every request to `/mcp/{bank}` goes through the same gate as the http api.
the gate lets a request in if it may read, and each call to `note` or `nap`
checks whether it may also write. a call it may not make comes back as a tool
error carrying the gate's refusal, the same text a refused `mnem note`
prints. a refusal from the memory itself, like a part that doesn't exist or a
summary that's already saved, is a tool error too, so the agent reads what to
do instead of a protocol failure. on a `public` server, anyone can wake,
recall and zoom, and wake never hands them a compression. whoever the gate let
in is who the database records as the writer, as with the http api.

the server keeps no mcp session. every request stands alone and passes the
gate on its own, so a restart costs a client nothing. a request carrying an
`Origin` header is refused with a 403, since only a browser sends one, and no
web page needs to talk to your memory.

with claude code, from the project the agent works in:

```bash
claude mcp add --transport http mnemosyne http://100.101.102.103:45732/mcp/default \
  --header "Authorization: Bearer $MNEMOSYNE_TOKEN" --scope local
```

`claude mcp list` then shows it as `✔ Connected`. in `tailnet` mode, a machine
on the tailnet can leave the header out.

## optmem directories

`mnem import <dir>` reads an OptMem memory directory and loads it into a bank
that exists and is empty:

- `LOG.txt`, one 320-byte record per memory (`#<id> <date> <text>`, padded
  with spaces, ending in a newline). a partial record at the end, left by a
  write that never finished, is skipped, as OptMem skips it.
- `TREE/<size>`, one 288-byte record per summary of blocks of that size, in
  order.
- `config`, whose `WAKE_LINES`, `ENTRY_CHARS`, `PART_CHARS` and `PART_LINES`
  become the bank's knobs.

every id stays what it was. the whole import is one transaction, and a summary
that doesn't fit the tree its memories form rolls all of it back.

`mnem export <dir>` writes a bank out in the same layout, into a directory
that is new or empty, with a `config` holding the bank's knobs. the layout is
what OptMem writes, so OptMem can carry on from it. the tests take a memory
OptMem itself built, import it, check that wake prints the same lines OptMem's
wake prints, and export it back byte for byte.

```text
$ mnem init
Created the memory optmem. Save a memory: mnem note "<one line>"

Print the instructions for your agents' CLAUDE.md or AGENTS.md: mnem instructions
$ mnem import tests/optmem/store
Imported 200 memories and 197 summaries into optmem. Read it: mnem wake
$ mnem export ./exported
Exported 200 memories and 197 summaries to ./exported.
```

## http api

`mnem` is a thin client, and anything that speaks http can do what it does.
every route lives under `/v1/banks/{bank}`, and every reply is plain text
written for the agent that reads it, except export's, which is JSON. a 2xx
carries the reply, a 4xx a refusal that says what to run instead (404 for a
bank that doesn't exist), and a 5xx a failure of the database. the
`/dashboard` routes answer with html for a browser instead, refusals
included.

| method | path | body | reply |
|---|---|---|---|
| `PUT` | `/v1/banks/{bank}` | | 201 when created, 200 when it was already there |
| `GET` | `/v1/banks/{bank}/wake?part=&mark=` | | one part of the wake document, part 1 by default, at the bank's current mark by default |
| `GET` | `/v1/banks/{bank}/wake?all=true` | | every part of the wake document, with nothing between them |
| `POST` | `/v1/banks/{bank}/notes` | `{"text", "date", "request"}` | the memory's id, maybe a compression |
| `GET` | `/v1/banks/{bank}/nap` | | the next compression nobody holds, if any |
| `POST` | `/v1/banks/{bank}/naps` | `{"block", "text"}` | saved, and the next compression |
| `GET` | `/v1/banks/{bank}/zoom?block=` | | the block's two halves |
| `GET` | `/v1/banks/{bank}/recall?pattern=` | | the newest matching memories |
| `POST` | `/v1/banks/{bank}/forget` | `{"block"}` | how many summaries went |
| `GET` | `/v1/banks/{bank}/config` | | the knobs |
| `POST` | `/v1/banks/{bank}/config` | `{"set": ["NAME=VALUE"]}` | the knobs after the settings |
| `POST` | `/v1/banks/{bank}/import` | a dump | how much was imported |
| `GET` | `/v1/banks/{bank}/export` | | a dump |
| `GET` | `/dashboard` | | the dashboard's banks page |
| `GET` | `/dashboard/banks/{bank}` | | the bank's wake document, as a page |
| `GET` | `/dashboard/banks/{bank}/halves?block=` | | the block's two halves, for the page to open in place |
| `GET` | `/dashboard/banks/{bank}/log?pattern=&source=&page=` | | the log, filtered and paged |
| `GET` | `/dashboard/banks/{bank}/compression` | | the summaries per size, waiting blocks and leases |
| `GET` | `/dashboard/banks/{bank}/forget?block=` | | what forgetting the block would drop |
| `POST` | `/dashboard/banks/{bank}/forget` | the form `block=` | a redirect back to the bank |
| `POST` | `/auth/login` | `{"password"}` | a session cookie |
| `POST` | `/auth/logout` | | the session ended |
| `POST` | `/mcp/{bank}` | json-rpc | mcp, as [mcp](#mcp) describes |
| `GET` | `/healthz` | | `ok` |

a note's `date` is `YYYY-MM-DD` and its `request` is a UUID, the id a retry
repeats. a dump is `{"knobs", "memories": [{"date", "text"}], "summaries":
[{"block", "text"}]}`, memories in id order and summaries by size, then
position. an import body may be up to 512 MiB.

a request proves who it is with `Authorization: Bearer <token>` or the
session cookie, as [access](#access) describes. `mnemosyne-program` says what
the client was run as, and replies start every command they name with it
(`mnem` when it is missing).

```text
$ curl -i -X PUT -H "authorization: Bearer $MNEMOSYNE_TOKEN" http://127.0.0.1:45732/v1/banks/curly
HTTP/1.1 201 Created
content-type: text/plain; charset=utf-8
content-length: 146
date: Tue, 01 Dec 2026 20:12:37 GMT

Created the memory curly. Save a memory: mnem note "<one line>"

Print the instructions for your agents' CLAUDE.md or AGENTS.md: mnem instructions
```

## running it

the flake exports `packages.default`, which holds both `mnem` and
`mnemosyned`, and `nixosModules.default`, which runs the server:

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
  };
}
```

`services.mnemosyne` takes `addresses` (`[ "127.0.0.1" ]` by default), `port`
(45732), `openFirewall` (off), `leaseSeconds` (120), `access` (`password`),
`tokensFile`, `passwordHashFile`, `tailnetCapability`, `tailscaleSocket` and
`package`. the module runs `mnemosyne.service` as a dynamic user with the
usual systemd hardening, keeps the database at
`/var/lib/mnemosyne/memory.sqlite`, readable by that user alone, and restarts
it 5 seconds after a failure. systemd hands the tokens and password files to
the service with `LoadCredential`, so they can stay readable by root alone.
the unit starts after `tailscaled.service` when tailscale is on, and reaches
its socket from inside the sandbox, since tailscaled answers `whois` to any
local user. on stop, the server finishes the requests in flight before it
exits.

every machine an agent runs on needs `mnem` and the server's address:

```nix
# every machine with an agent on it, nixos or nix-darwin
{ config, inputs, pkgs, ... }:
{
  environment.systemPackages = [
    inputs.mnemosyne.packages.${pkgs.stdenv.hostPlatform.system}.default
  ];
  environment.variables.MNEMOSYNE_URL = "http://100.101.102.103:45732";
  # only off the tailnet, or when the server's access mode asks for tokens
  environment.variables.MNEMOSYNE_TOKEN_FILE = config.age.secrets.mnemosyne-token.path;
}
```

the module doesn't put `mnem` on the server's own path either, so add the
package there too if an agent runs on it. without nix, `cargo build --release`
gives you both binaries, and `mnemosyned --database memory.sqlite
--tokens-file tokens` is the whole setup.

## sharp edges

a few things mnemosyne leaves to you:

- **it speaks plain http.** tokens, the password and session cookies cross
  the network as they are unless something wraps them. on a tailnet,
  wireguard does. anywhere else, put a proxy that terminates TLS in front,
  listen on loopback for it, and have it set `X-Forwarded-Proto` so the
  cookie comes back `Secure`.
- **access is all or nothing per server.** a caller that gets in reads or
  writes every bank. a memory that needs other people kept out goes on a
  server of its own.
- **sessions live in the server's memory.** a restart signs every browser
  out. the tokens and the password hash are read once at start, so a new
  token takes a restart too.
- **leases live in the server's memory.** a restart forgets them. the worst
  that does is two agents writing the same summary, and the server refuses
  the second one.
- **dates come from the client.** a memory carries the local date of the
  machine that wrote it, or the server's for a note through mcp, so two
  machines in different time zones can stamp neighbouring memories a day
  apart. the order is the ids, never the dates.
- **import goes into an empty bank only.** there is no merging two memories.
  import into a new bank and point `MNEMOSYNE_BANK` at it.

## file structure

```text
.
├── .github/              # checks for every pull request, releases to the cache
├── flake.nix             # the package, the nixos module, the checks and a dev shell
├── docs/                 # the dashboard screenshot above
├── nix/
│   ├── package.nix       # the crane build, with the tests and clippy as checks
│   ├── checks.nix        # the vm test, on linux only
│   ├── test.nix          # the nixos module, booted in two vms and hammered from four shells
│   └── modules/
│       ├── common.nix    # services.mnemosyne's options
│       └── nixos.nix     # mnemosyne.service
├── src/
│   ├── core/             # the memory model and every reply's text. no io
│   ├── store.rs          # every bank in one SQLite database
│   ├── lease.rs          # which compression is out with which agent
│   ├── service.rs        # every operation, from request to reply text
│   ├── auth.rs           # who may read and write, checked before every request
│   ├── auth/             # the access table, tokens, the password, sessions and tailnet whois
│   ├── server.rs         # the http routes
│   ├── server/
│   │   ├── web.rs        # the dashboard's routes, its gate and its headers
│   │   └── web/          # its pages, stylesheet, script and icon
│   ├── mcp.rs            # the mcp tools at /mcp/{bank}
│   ├── api.rs            # what goes over the wire
│   ├── client.rs         # the http client mnem uses
│   ├── optmem.rs         # OptMem's directory layout, read and written
│   └── bin/
│       ├── mnem.rs       # the cli
│       └── mnemosyned.rs # the server
└── tests/
    ├── golden/           # cover, pending and paginate, as OptMem computes them
    ├── optmem/           # a memory OptMem itself built, and how it wakes
    ├── model.rs          # the tree, the blocks and the admission rules
    ├── replies.rs        # every reply's exact text
    ├── server.rs         # parallel notes, leases and stable parts, over http
    ├── access.rs         # every access mode against every kind of caller
    ├── auth.rs           # tokens, sessions and wrong passwords, over http
    ├── mcp.rs            # every tool and who may call it, through the mcp sdk's client
    ├── cli.rs            # mnem instructions, mnem init and mnem wake --all
    ├── dashboard.rs      # every page per access mode, escaping, forget and the log
    ├── store.rs          # who wrote what, the log newest first, what a forget drops
    └── optmem.rs         # import, wake and export through mnem
```

## releases

every pull request builds every check on x86_64-linux, aarch64-linux and
aarch64-darwin. the nixos vm test needs kvm, so it runs on x86_64-linux
alone. its commits have to follow conventional commits. the version lives in
`Cargo.toml`, and a pull request has to raise it unless it's labeled
`no-release`.

once a new version lands on `main`, ci builds mnemosyne for all three systems,
pushes the builds to `https://cache.r3dlust.com` and tags the release. if a
pull request already checked the exact tree that landed, the release reuses
that run instead of checking it all again. a machine that would rather not
compile mnemosyne can just use the cache:

```nix
nix.settings = {
  substituters = [ "https://cache.r3dlust.com" ];
  trusted-public-keys = [
    "cache.r3dlust.com-1:Wdkf9mes2ued0P7C7CL3Jax1b4KPuJwQpM3h4G/Z+yI="
  ];
};
```

leave mnemosyne's own `nixpkgs` alone (no `inputs.nixpkgs.follows`), though.
the cache holds the build of mnemosyne's exact inputs, and a different nixpkgs
means a different build, which every machine then gets to compile for itself.

## hacking on it

```bash
nix develop        # the toolchain, plus python for the fixture scripts
cargo test         # the tests. the server ones run real servers on throwaway databases
nix flake check    # the tests, clippy and the package, plus the vm test on linux
```

the server tests run the real http server on a random port over a temporary
database and talk to it the way `mnem` does: parallel notes with retries,
two agents fighting over a lease, and summaries saved halfway through someone
else's wake. the mcp tests start the same server and call every tool through
the official rust mcp sdk's own client. the numbers that decide what wake prints are checked against
fixtures that OptMem's own functions computed (`tests/golden/generate.py`),
and `tests/optmem/generate.py` has OptMem build a whole memory for the import
test. it runs OptMem with `MEMORY_DIR` pointed at a fresh temporary directory,
so regenerating it never touches a real memory.

the vm test boots the module, sends 100 notes from four shells at once,
checks that they got ids 0 to 99 with nothing lost or doubled, writes every
summary, restarts the service and wakes through all of it. then it checks
`password` mode refuses mnem without its token, signs in with the password,
writes and reads the dashboard with the cookie until it signs out, and boots a second machine in
`public` mode that lets anyone read and only a token write. a vm has no
tailnet, so the tailnet modes are checked by `tests/access.rs`, against a fake
tailscaled answering `whois` on a unix socket.

---

your agents will now remember everything they're told, on every machine.
whether they listen is a separate problem.
