# Stoe

A sto reads one weave, holds records, and moves them as the weave says.
A weave is a file of data, not code: the states a record may be in, the
ways out of each, and the one command a state may run. Stoe is the
project: the sto, the hosts that run it, and the tools that check and
draw a weave.

---

Say you're hiring. An application goes through stages: received, phone
screen, interview, offer. Each stage has rules. The interview only
happens if the phone screen passed. The offer only goes out if the panel
approved and the references came back.

You could track this in a spreadsheet and hope nobody skips the rules. Or
you could write it as a weave and give it to a sto:

- **The states.** `received`, `screened`, `interviewed`, `offered`,
  `rejected`. A record, the application, is always in exactly one.
- **The ways out.** From each state, the ways a record may leave it, each
  behind the condition that opens it, tried in the order written. The
  first open one is taken.
- **The commands.** A state may run one command, handed the record. How
  the command ended picks the way out: `completed` when it ended with
  status 0, `failed` when it did not.

Everything between a record's arrival and where it ends, which state it
is in, since when, what each command said, is the sto's own business, and
it keeps all of it. Someone outside only posts a record and reads where it
stands.

## Why you'd use it

A checklist works once. A sto works every time, mechanically, without
anyone having to remember the rules. A record cannot reach `offered`
except by a way out the weave writes, and every move is kept in the
record's log, with the time, the reason, and what each command said.

The same weave runs on a laptop, in a container, on Fly.io or on a
Cloudflare Worker. What differs is the threading: the file that says how
one weave is deployed in one place.

## When a sto fails

Three things can fail, and each gets its own reply. **Input** goes back
to the caller: the record is not held, and the reply says why. A
**local** failure (the store) fails the step, and no move is kept. A
**construction** failure stops the process: a sto either starts valid, or
does not start, and it says every fault it found.

Nothing fails quietly. There is no fourth result that means "nothing
happened".

## Getting it

Stoe has not been released, and nothing is published: no binary, no
image. You get it from a checkout of this repository:

```bash
git clone https://github.com/hopecurrent/stoe.git
cd stoe
scripts/setup     # once on a new machine: installs what is missing, says what is here
./check           # fmt, clippy, every test, the coverage floor
```

`scripts/setup --check` only says what is there. Then run a sto with
`cargo run --bin sto --`, as below. `cargo build --release --bin sto`
leaves the binary in `target/release/sto`.

Nothing has been deployed anywhere yet. What a first release would be is
written in [`design/release.md`](design/release.md).

## Run it yourself

The easy example is [`examples/issues/`](examples/issues): a weave that
takes an issue in and checks that it follows a format, with `jq`. From
the root of the repository, with `jq` on the machine:

```bash
cargo run --bin sto -- examples/issues/issues.sto.json
```

The weave alone is enough: the host finds the command `validate` in the
`leaves` folder beside the weave. Post an issue that follows the format,
and one that does not:

```bash
curl -X POST localhost:3000/records -H 'content-type: application/json' \
  -H 'Idempotency-Key: "issue-1"' \
  -d '{"title":"The login page is slow","body":"It takes ten seconds to load."}'
curl -X POST localhost:3000/records -H 'content-type: application/json' -d '{"title":""}'
curl localhost:3000/held
```

The body of a post is the record itself, any JSON object.
`Idempotency-Key` is the post's own ID, a string in double quotes: the
same key sent again is answered as the first time, and no second record
is held. With no key, every post is a new record. The first issue is held
in `accepted`, the second in `rejected`, and `curl localhost:3000/records/2`
shows the second with its log, `validate`'s reasons included.
[Its README](examples/issues/README.md) runs the same weave with its
command in a container, and on Fly.io.

## A weave

This is the issues weave, whole:

```json
{
  "weavecode": 0.1,
  "start": "posted",
  "state": {
    "posted": {
      "run": "validate",
      "move": [
        { "completed": "accepted" },
        { "failed": "rejected" }
      ]
    },
    "accepted": {},
    "rejected": {}
  }
}
```

`"weavecode": 0.1`, the weavecode version, is required: a weave that says
any other, `1` included, is refused. `start` is the state a posted record is
placed in; a post may name another, `POST /records?state=<state>`, and a
state the weave does not have is refused. Under `state`, each state may
have one command and its ways out under `move`:

- `run` runs the command and leaves the record as it was; `take` replaces
  the record with what the command printed, on exit 0 only; `query`
  brings back JSON the ways out after it may read, as `{ "query": … }`.
  The command is handed the record on its standard input.
- A way out is `{ "completed": "<state>" }`, `{ "failed": "<state>" }`,
  `{ "when": <condition>, "go": "<state>" }`,
  `{ "after": "30m", "go": "<state>" }`, or `{ "otherwise": "<state>" }`.
  A condition is built from `field`, `query`, `eq`, `ne`, `lt`, `le`,
  `gt`, `ge`, `all`, `any` and `not`.
- A record with no way out open after its command ends is gone, and the
  host says so in one line.
- `"event": { "fields": ["repo", "issue"] }` at the top names fields of
  the record that every event about it carries, as `data.record`. A way out
  may have `"event": { "name": "answered", "fields": ["usage"] }`: the
  move that takes it says `name` as `data.event`, and carries those fields
  too.

A weave's file ends in `.sto.json`. [`schema/`](schema) holds a JSON
Schema for a weave and for a threading.

A weave can run commands, and a host runs every weave the same way,
wherever it came from. Do not run a sto you do not trust.

## A threading

A threading is everything a host is told, as data. This is
[`examples/dev.json`](examples/dev.json), the threading of the other
example, [`examples/weaves/dev.sto.json`](examples/weaves/dev.sto.json):

```json
{
  "weave": "weaves/dev.sto.json",
  "port": 3000,
  "data": "dev.journal",
  "leaves": {
    "work": { "command": "scripts/work", "limit": "10m" },
    "check": { "command": "scripts/check", "limit": "10m" }
  }
}
```

| key | what it says |
|---|---|
| `weave` | the weave's file, found from the threading's folder |
| `port` | the port; 3000 when no one says |
| `listen` | the address; `127.0.0.1` when no one says |
| `data` | the file the records are kept in, so a restart loses none; memory when no one says |
| `leaves` | each command by name: what runs, and its time limit (thirty minutes when none is written) |
| `token` | the variable holding the one shared token, `{ "env": "STOE_TOKEN" }`; every request but `GET /health` then needs `Authorization: Bearer <token>` |
| `adapters` | where the six events go: a command, or an address ([`adapters/`](adapters)) |
| `log_keep` | how much of a command's stderr a record's log keeps; 8 KB when no one says |
| `image` | the weave's image: on a laptop each command runs in a new container of it |
| `variables` | the variables a laptop hands that container |

A key the threading does not know is an error, and the host says every
key it knows. The flags `--weave`, `--port`, `--listen`, `--data` and
`--run <name>=<command>` each say one of these, and a flag given beside
`--host` stands over the file.

The host finds a command in this order: the threading's `leaves`, then
the file named for it in a `leaves` folder beside the weave. The
machine's command path is never searched. A host with no command for a
state that runs one does not start, and says where it looked.

A host listens on `127.0.0.1` unless it is told another address: anyone
who can reach the port can post a record, and so have a command run.
`--listen 0.0.0.0` listens on every interface.

## What a sto serves

| request | what it does |
|---|---|
| `POST /records` | holds the body as a record; `?state=<state>` names where |
| `GET /held` | every record held, each `{"id","state","since","record"}` |
| `GET /records/{id}` | one record, with its log |
| `GET /health` | running, the build, the weavecode version, the weave's name and SHA-256; needs no token |
| `GET /.well-known/stoe.json` | the manifest |

Six events, as CloudEvents, go to the adapters the threading lists: a
record posted, refused, moved or gone, and a command started or ended.
Each carries the fields of its record that the weave names, up to 16 KiB.
An adapter that fails stops nothing.

## The tools

`sto` also says what a weave does, and touches no clock and no network
doing it:

- `sto check <weave>` prints every fault, `file:line:column: message`,
  then each warning. `--json` prints them as data; `--host <threading>`
  also says each command the host would not find.
- `sto graph <weave>` draws every state and every way out, as Mermaid, or
  with `--format dot` or `--format svg`.
- `sto lsp` is a language server: an editor gets the faults as a weave is
  typed, goes to a state, renames one, and shows on hover what it does.
- `sto dash <threading>…` serves one page on `127.0.0.1:3001` that shows
  each sto's health, its drawing with the records in each state, a
  record's log, and what happened. It reads ClickHouse as the reader
  `CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY` hold
  (`adapters/README.md`).

## The dev example: work done by an agent

`examples/weaves/dev.sto.json` takes a piece of work, has an agent do it,
and checks what came back. Its start, `queued`, takes `work`; `checking`
runs `check`; a piece of work still in `queued` after thirty minutes is
`abandoned`. From the root of the repository:

```bash
STOE_AGENT='your-agent-command' cargo run --bin sto -- --host examples/dev.json
```

Then post a piece of work:

```bash
curl -X POST http://localhost:3000/records -H 'content-type: application/json' \
  -H 'Idempotency-Key: "wi-1"' -d '{
  "id": "wi-1",
  "repository": "/path/to/your/repository.git",
  "base": "the commit to start from",
  "brief_path": "briefs/wi-1.md",
  "red_tests": ["./check"],
  "allowed_paths": ["src/"]
}'
```

[`scripts/work`](scripts/work) clones the repository, starts the branch
`work/<id>` from `base`, runs `STOE_AGENT` in the checkout, commits what
it changed, runs each red test, pushes the branch, and prints the record
with the branch, the commit, the files changed and the tests now green.
When the work cannot be done it exits 1, and the record takes `failed`.
[`scripts/check`](scripts/check) then checks that every red test is
green, that every changed file is under an allowed path, that the branch
merges into `base`, and the checks `STOE_CHECKS` names. Each script's
header says what it reads. They need `git` and `jq`, and the repository
must be one you can push to. `curl localhost:3000/held` shows where the
work stands, and `curl localhost:3000/records/1` its log.

The agent is whatever command you set `STOE_AGENT` to. It is run with
`sh -c` in the checkout, with the brief's text on stdin and its path in
`$STOE_BRIEF`; what it leaves changed is the work. Nothing is bundled and
nothing is assumed about it, so start with something free, a script of
your own. If your agent hangs, the leaf's `limit` ends it: after ten
minutes the host kills the command and everything it started, and the
record takes `failed`.

### The agent runs in a container

The agent, and the building and testing of what it wrote, run in a
container on your machine and not directly on it. To the host the leaf is
still a command with a record on its stdin and one on its stdout.

Build the image once. It takes a few minutes and about 2 GB:

```bash
scripts/build-agent-image
```

It is `stoe-agent:local`, from
[`containers/agent/Dockerfile`](containers/agent/Dockerfile): Debian with
git, jq, curl, a C toolchain, Node, the [pi](https://pi.dev) coding agent
and Rust. Build it again when
[`scripts/work-inside`](scripts/work-inside) changes: the image holds a
copy.

`scripts/work` runs on your machine: it clones the repository into a
fresh scratch directory, starts one container, and when the container
ends it takes the branch out of the checkout and pushes it.
`scripts/work-inside` runs in the container: it runs the agent, commits,
and runs each red test.

What the container can see:

- the checkout, mounted to write: a copy of the repository at `base`, with
  no remote, sharing no file with the repository it came from;
- the record, on its stdin, and the brief, which is in the checkout;
- one variable of yours, the agent's model key;
- the network, outbound. It is not restricted yet: the agent has to reach
  its model, and so far anything inside can reach anything else too.

What it cannot see: your home directory, any other file of your machine,
the repository the checkout was cloned from, any git credential, the
docker socket. It never pushes. It runs as you and not as root, with every
capability dropped, no new privileges, and a limit on memory, CPUs and
processes. It is removed when it ends, and it ends when the script outside
does, however that ends: the leaf's `limit` reaching it included.

`scripts/work` reads these from the environment of the sto's host:

| variable | what it says | when it is left out |
|---|---|---|
| `STOE_WORK_IN` | where the agent runs: `container` or `host` | `container` when docker is running, else `host` |
| `STOE_AGENT` | the command that does the work | in a container, the image's: pi, below. On the host it is required |
| `STOE_AGENT_KEY_VAR` | the name of the variable that holds the agent's model key; it is handed to the container with its value | `OPENROUTER_API_KEY` |
| `STOE_AGENT_IMAGE` | the image | `stoe-agent:local` |
| `STOE_WORK_MEMORY`, `STOE_WORK_CPUS`, `STOE_WORK_PIDS` | what the container may use | `4g`, `2`, `512` |
| `STOE_SCRATCH` | where checkouts are made, and removed afterwards | `~/.cache/stoe-work` for a container, `$TMPDIR` on the host |

Docker must be able to share the scratch directory with the container.
Under your home directory it can, on Docker Desktop and on colima alike.

The agent the image runs, unless you set `STOE_AGENT`, is pi with a small
model, given the brief as its prompt:

```bash
pi -p --no-session --no-approve --model openrouter/deepseek/deepseek-v4.1-flash-1017 "$(cat)"
```

pi reads its OpenRouter key from `OPENROUTER_API_KEY`, so with that set in
the terminal the sto is started from, `cargo run --bin sto -- --host
examples/dev.json` is all it takes. That agent costs money: each piece of
work is a request to a model you pay for.

To run on your machine instead, with no container and no image, set
`STOE_WORK_IN=host` and `STOE_AGENT`. Then the agent runs as you, in a
checkout under `$TMPDIR`, and can see what you can.

## Where a sto runs

| place | how far it was proved |
|---|---|
| a laptop, the `sto` binary | `./check` on every commit; the examples by hand |
| a laptop, each command in the weave's image | by test, and once with real Docker |
| Fly.io: the host inside the weave's image | the image run locally the way Fly.io would (`scripts/test-fly-image`); no real deploy |
| a Cloudflare Worker: one Durable Object, a command in a container | run locally under `wrangler dev`; never on Cloudflare |

`scripts/deploy <directory> fly|cloudflare` deploys a weave's directory
and asks the place's `GET /health` until it serves that weave; it has made
dry runs only. [`design/hosts.md`](design/hosts.md) sets the places side
by side, and [the guide](guides/runner-on-cloudflare.md) says how a
container is reached on a Worker and what it costs.

A store saved before 2026-12-10 is not read: remove the journal file named
by `data`, and on a Worker the object's storage, before upgrading.

## How it is built

The engine is a table-driven state machine with no input or output
inside it: a host hands `step` what arrived and the time, and it returns
the moves, the commands to start, and when to wake next. `way_out()` in
`crates/core/src/walk.rs` takes a record's first open way out;
`crates/engine/src/step.rs` moves the records; the host, written once, is
`crates/host/src/host.rs`. The laptop's binary (`crates/server`) and the
Worker (`crates/worker`) each run it, and neither knows a weave by name:
the binary reads it from a file, and a Worker is handed it as data.
[`AGENTS.md`](AGENTS.md) says each part.
