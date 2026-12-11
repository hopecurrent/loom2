# Loom

A loom checks one thing. Several looms together move work from start to
finish, with no central server and no step that can be skipped or weakened.

---

Say you're hiring. An application goes through stages: received, phone
screen, interview, offer. Each stage has rules. The phone screen happens
after the application is reviewed. The interview only happens if the phone
screen passed. The offer only goes out if the interview panel approved and
the reference check came back.

You could track this in a spreadsheet and hope nobody skips the rules. Or
you could give it to a loom.

A loom is three declarations:

- **What comes in** — the kind of record it handles (an application)
- **The rules** — what must be true to move from one stage to the next
  (phone screen passed, panel approved, references checked)
- **What comes out** — the permanent record it produces (an offer letter,
  a rejection with reasons)

Everything between entry and exit — who's holding it, whether it timed out,
whether it got resubmitted — is the loom's own business. The rest of the
system only sees what enters and what leaves.

## Why you'd use it

A checklist works once. A loom works every time, mechanically, without
anyone having to remember the rules.

A pipeline breaks when you add a step — you have to wire it in, test the
wiring, make sure you didn't break the step before it. A loom doesn't
touch existing looms when you add a new one. It declares what it reads and
what it writes, and plugs in.

No loom trusts any other. If the interview loom says the candidate passed,
the offer loom still checks that the references came back. Every step
re-verifies.

## The weave

One loom gates one thing. Connect several and you have a weave.

A hiring weave: the application loom feeds the interview loom. The
interview loom feeds the offer loom. The offer loom produces the final
decision. Each runs independently. Each checks its own rules. If you add a
background check step, you deploy a new loom and point it between interview
and offer — nothing else changes.

The same pattern works for code (a dev loom feeds a CI loom feeds a
retrospective loom), for design (a proposal loom feeds a spec loom feeds a
dev loom), for experiments, for procurement, for anything with stages and
rules.

Looms find each other by declaring what they consume and what they produce.
The graph emerges from those declarations. No orchestrator. No pipeline
config.

## When a loom fails

Four things can fail, and each is replied to differently. **Input** goes back
to the caller: the record is not accepted, and the response carries the
gate's own message. An **upstream** is retried: the cursor stays where it
was, so nothing is skipped and nothing is invented. A **local** failure
(the store) fails the step, and the transition is not
committed. A **construction** failure stops the process: a loom either
starts valid, or does not start.

Nothing fails quietly. There is no fifth result that means "nothing
happened".

## Quick start

```bash
scripts/setup                # once on a new machine: installs what is missing, says what is here
cargo test --workspace       # every test
cargo clippy --workspace --all-targets -- -D warnings
cargo run --bin loom -- --loom examples/definitions/dev.json --port 3000   # /.well-known/loom.json
```

## Run it yourself

Three looms on one machine do a piece of work from start to finish: `dev`
hands the work out and gates what comes back, `runner` has the work done,
and `ci` admits the result. They are examples, not part of the host: each
is a definition file under [`examples/definitions/`](examples/definitions)
and has a host document under [`examples/`](examples), and one command
starts it. Start each in its own
terminal, from this directory:

```bash
cargo run --bin loom -- --host examples/dev.json
cargo run --bin loom -- --host examples/ci.json
LOOM_AGENT='your-agent-command' cargo run --bin loom -- --host examples/runner.json
```

A host document is everything a host is told, as data. This is the
runner's:

```json
{
  "loom": "examples/definitions/runner.json",
  "port": 3002,
  "upstreams": {
    "http://127.0.0.1:3000": { "lease": "queued" }
  },
  "notify": ["http://127.0.0.1:3000"],
  "poll": "1h",
  "data": "runner.journal",
  "leaves": {
    "work": {
      "command": "scripts/work",
      "limit": "10m",
      "results": { "worked": "reported", "work-failed": "failed" }
    }
  }
}
```

`loom` is the definition: the path of a definition written as JSON. No
host knows a definition by name, so a loom is always started from its
file. `data` is the file its records are kept in, and `leaves`
binds each effect the definition names to the command that carries it out,
with a time limit. A key the document does not know is an error.

The host finds an effect's command in three places, the first that has
one: the host document's `leaves`; the run in the definition, which may
carry its command, `{ "effect": "check", "results": ["green", "red"],
"sh": "./check" }`; and the file named for the effect in a `leaves` folder
beside the definition's file, `leaves/check`. The machine's command path
is never searched.
A host with no command for an effect a way out runs does not start, and
says where it looked. A leaf in the host document may name only a `limit`
or `results`, and its command is then found the same way.

A loom notifies its downstreams, and a notified host polls that upstream.
`notify` lists the address of each loom that has this one as an upstream.
When a step produces records, the host sends each of them `POST /notify`
with `{"from": "<its own address>"}`: it says "I have something new" and
carries no record. A host that is notified polls the upstream the
notification is from, at once, when that address is one of its
`upstreams`; from any other address it does nothing, and every notification
is replied to with 204 either way. The records still travel by the poll. A
notification may be lost, and is not sent again: `poll`, how often the
upstreams are asked regardless, is what brings the record then. It is
`"1s"` when it is left out, an hour here because the looms notify each
other, and `"off"` is no regular poll at all.

A definition names its entry states, the states a record that arrives may
be placed in, and names no other loom. The host document says where each
record is placed: it binds each source and record type to one entry state.
There are three sources. `upstreams` gives, for the address of each loom to
poll, each record type to ask it for and that type's entry state: this
runner asks the dev loom for `lease` records and places them in `queued`.
`posted` does the same for what is sent with `POST /records`; the dev
loom's document says `"posted": { "work-item": "queued" }`. A leaf is a
source too: its command replies with one of the results its run declares,
naming it with a top-level `"result": "<name>"` in what it prints, which
it may leave out only when its run declares one result, or by its exit
status when it prints nothing, 0 the first and 1 the second; and
`<effect>-failed` when it broke, which only the host makes.
The leaf's `results` bind a result to an entry state where the result has
a way of its own to go; the runner checks a `worked` in `reported`. An
reply with no entry state bound is the input to the record that ran
the effect, and is not kept. Posted and polled records have no default: one from a source
and of a type the document binds to nothing is refused, with the reason.
A binding to a state the definition does not name as an entry state stops
the host starting. So the same definition runs anywhere: move a loom and only the
addresses in the host documents change.

A host listens on `127.0.0.1` unless it is told another address, with
`"listen"` in the host document or `--listen`: anyone who can reach the
port can post a record, and so have a command run. `--listen 0.0.0.0`
listens on every interface; the container image passes it, because a
container's loopback is not reachable from outside the container.

Some flags say one of these things too (`--loom`, `--port`, `--listen`,
`--data`, `--poll-ms`, `--run`), and a flag given beside `--host` stands over the
document: `--port 4002` moves this runner and changes nothing else. No
flag binds a source to an entry state, or lists whom to notify: that is
said in a host document.

Then post a work item to the dev loom:

```bash
curl -X POST http://localhost:3000/records -H 'content-type: application/json' \
  -H 'Idempotency-Key: "wi-1"' -d '{
  "id": "wi-1", "kind": "fix",
  "repository": "/path/to/your/repository.git",
  "base": "the commit to start from",
  "brief_path": "briefs/wi-1.md",
  "red_tests": ["./check"],
  "allowed_paths": ["src/"]
}'
```

The body is the record itself, any JSON object. `Idempotency-Key` is the
post's own ID: the same key sent again is answered as the first time, and
no second record is held. With no key, every post is a new record.

`curl http://localhost:3000/held/work-item` shows where it stands, and
`curl http://localhost:3000/records/candidate` shows the commit once the
work has passed the gate. A loom serves what it holds at `/held/{type}`,
each record with its state, and what it produced at
`/records/{type}?since=`, which is what a downstream polls. What the runner
sends back is a record of its own on the dev loom, at `/held/work-result`,
and so is the ci loom's result, at `/held/admission`: the work item hears
of each, and nothing is copied onto it. Each loom keeps its records in a `.journal` file
in this directory, so stopping one loses nothing; delete the three files
to start again from nothing.

A store saved before 2026-12-10 is not read. A loom now holds a record
under an ID of its own and keeps nothing else about it, so a journal file
or a Worker's storage written earlier does not open. Remove the journal
file named by `data` before upgrading, and on a Worker the object's
storage, then post the work again.

The runner's definition runs one effect, `work`, on its way out of
`queued`, and declares the one result its command gives:
`.run("work", ["worked"])`. The `work` leaf tells the runner's host which
command does the work, and binds `worked` to `reported`, where the runner
checks its red tests, and `work-failed` to `failed`, where it is held.
[`scripts/work`](scripts/work) clones the repository, starts the
branch `work/<id>` from `base`, runs `LOOM_AGENT` in the checkout, commits
what it changed, runs each red test, and pushes the branch. What it prints
is the whole result, named `"result": "worked"`: the branch, the commit,
the tests that are green, the files that changed, and the work item's ID,
repository, red tests and allowed paths said again. When the work cannot
be done it exits 1, and the host returns `work-failed`. It needs `git` and `jq`, and the repository must
be one you can push to. When docker is running, the agent and the tests
run in a container, which needs an image built once:
[the agent runs in a container](#the-agent-runs-in-a-container).

The agent is whatever command you set `LOOM_AGENT` to. It is run with
`sh -c` in the checkout, with the brief's text on stdin and its path in
`$LOOM_BRIEF`; what it leaves changed is the work. Nothing is bundled and
nothing is assumed about it, so start with something free, a script of
your own. The dev loom's lease is thirty minutes. Work that fails, or comes
back with a red test still red or a file changed outside the allowed
paths, does not reply to the work item: its lease runs out and it is leased
again, and the runner starts that second lease as new work. A lease
shorter than the work takes would start the work a second time beside
itself, so keep the lease at least as long as the leaf's `limit`; it is
the `after` on `leased`, and the `lease_expiry`, in
[`examples/definitions/dev.json`](examples/definitions/dev.json). If your
agent hangs, the leaf's `limit` ends it: after ten minutes
the host kills the command and everything it started, and the runner hears
that the work failed because it ran out of time. A leaf that writes no
limit has thirty minutes.

## The agent runs in a container

The agent that does the work, and the building and testing of what it
wrote, run in a container on your machine and not directly on it. Nothing
else changes: to the runner's host the leaf is still a command with a
record on its stdin and one on its stdout.

Build the image once. It takes a few minutes and about 2 GB:

```bash
scripts/build-agent-image
```

It is `loom-agent:local`, from
[`containers/agent/Dockerfile`](containers/agent/Dockerfile): Debian with
git, jq, curl, a C toolchain, Node, the [pi](https://pi.dev) coding agent
and Rust (stable, with clippy and rustfmt). Build it again when
[`scripts/work-inside`](scripts/work-inside) changes: the image holds a
copy.

The work is in two parts. [`scripts/work`](scripts/work) runs on your
machine: it clones the repository into a fresh scratch directory, starts
one container, and when the container ends it takes the branch out of the
checkout and pushes it. [`scripts/work-inside`](scripts/work-inside) runs
in the container: it runs the agent, commits, and runs each red test.

What the container can see:

- the checkout, mounted to write: a copy of the repository at `base`, with
  no remote, sharing no file with the repository it came from;
- the lease, on its stdin, and the brief, which is in the checkout;
- one variable of yours, the agent's model key;
- the network, outbound. It is not restricted yet: the agent has to reach
  its model, and so far anything inside can reach anything else too.

What it cannot see: your home directory, any other file of your machine,
the repository the checkout was cloned from, any git credential, the
docker socket. It never pushes. It runs as you and not as root, with every
capability dropped, no new privileges, and a limit on memory, CPUs and
processes. It is removed when it ends, and it ends when the script outside
does, however that ends: the leaf's `limit` reaching it included.

Out here, nothing in the checkout is run after the container has had it:
the branch is fetched from it into a clone the container never saw, and
pushed from there.

`scripts/work` reads these from the environment of the runner's host:

| variable | what it says | when it is left out |
|---|---|---|
| `LOOM_WORK_IN` | where the agent runs: `container` or `host` | `container` when docker replies, else `host` |
| `LOOM_AGENT` | the command that does the work | in a container, the image's: pi, below. On the host it is required |
| `LOOM_AGENT_KEY_VAR` | the name of the variable that holds the agent's model key; it is handed to the container with its value | `OPENROUTER_API_KEY` |
| `LOOM_AGENT_IMAGE` | the image | `loom-agent:local` |
| `LOOM_WORK_MEMORY`, `LOOM_WORK_CPUS`, `LOOM_WORK_PIDS` | what the container may use | `4g`, `2`, `512` |
| `LOOM_SCRATCH` | where checkouts are made, and removed afterwards | `~/.cache/loom-work` for a container, `$TMPDIR` on the host |

Docker must be able to share the scratch directory with the container.
Under your home directory it can, on Docker Desktop and on colima alike.

The agent the image runs, unless you set `LOOM_AGENT`, is pi with a small
model, given the brief as its prompt:

```bash
pi -p --no-session --no-approve --model openrouter/deepseek/deepseek-v4.1-flash-1017 "$(cat)"
```

pi reads its OpenRouter key from `OPENROUTER_API_KEY`, so with that set in
the terminal the runner is started from, this is all it takes:

```bash
cargo run --bin loom -- --host examples/runner.json
```

That agent costs money: each piece of work is a request to a model you pay
for. For another agent, set `LOOM_AGENT`, add what it needs to the
Dockerfile, and name its key in `LOOM_AGENT_KEY_VAR`.

To run on your machine instead, with no container and no image:

```bash
LOOM_WORK_IN=host LOOM_AGENT='your-agent-command' cargo run --bin loom -- --host examples/runner.json
```

Then the agent runs as you, in a checkout under `$TMPDIR`, and can see
what you can.

## The runner on Cloudflare

The runner loom can be hosted on a Cloudflare Worker, and then each piece of
work is done in a container that exists only while the work runs. The host
document is the one the binary reads; a leaf is still a command. It has been
built and run locally under `wrangler dev`, and has not been deployed.

[The guide](guides/runner-on-cloudflare.md) has what you need, how to try it
on your machine, how to deploy it, what a container can reach, and what it
costs. [`design/hosts.md`](design/hosts.md) sets the places a loom runs side
by side.

## A loom is data

The three looms above are each one JSON document under
[`examples/definitions/`](examples/definitions), and nothing of them is
written in Rust: its
states, each with its ways out in order, its entry states, what it
consumes, and what it produces. This is the ci loom, whole:

```json
{
  "gate": "merge, type, and lint checks green",
  "entries": ["queued"],
  "state": {
    "queued": { "move": [{ "go": "testing" }] },
    "testing": {
      "move": [
        {
          "when": {
            "all": [
              { "field": "merge_ok" },
              { "field": "type_ok" },
              { "field": "lint_ok" }
            ]
          },
          "go": "admitted"
        },
        { "otherwise": "rejected" }
      ]
    }
  },
  "consumes": ["candidate"],
  "produces": [
    { "record": "admission", "on_entering": "admitted" },
    { "record": "rejection", "on_entering": "rejected" }
  ]
}
```

A host serves any definition file the same way: put its path in the host
document, `"loom": "examples/definitions/ci.json"`, or give it to
`--loom`. Nothing is compiled for it, and no Rust type describes its
record: the record is the JSON that arrived. A name that is not a file is
not a definition: `loom --loom dev` stops with `loom: definition dev: No
such file or directory (os error 2)`.

A way out that has something done says so with `run`: the effect, and the
results its command may give, `{ "effect": "check", "results": ["green",
"red"] }`. The way out then waits for one of them, or for the effect's
failure, `{ "failed": "check" }`; a loom that does not listen for each does
not start. A result arrives as a record of its own, naming the record
that ran the effect. Where the host document binds it to an entry state it
is held there and moves on its own way, as the runner's `worked` does;
otherwise it is the input to the record that ran the effect and is not
kept. The command after a result is given that result's fields as
`.input`, beside the record as `.record`.

A loom of your own may be that file alone: `loom looms/check.json`. With no
host document, a record posted of a type the definition consumes enters its
entry state, when it names one; when it names several, a host document says
which. Each effect's command is then the `sh` its run carries, or the file
`leaves/<effect>` beside the definition, and its exit status picks the
result when it prints nothing: 0 the first, 1 the second.

A definition can run commands, whether it carries them or names an effect
the host has a command for, and a host runs every definition the same way,
wherever it came from. Do not run a loom you do not trust.

## How it is built

The engine is a table-driven state machine. Write a table of legal
transitions, each behind the rule that opens it, and connect an adapter
for storage and communication. Both are swappable. Each step the engine
tries each record that is due against its table and takes the one
transition whose rule passes; nothing else has to say what to try next.

That is the whole specification: a loom's definition is a document, as
the examples in `examples/definitions/` are; `way_out()` in
`crates/core/src/walk.rs` takes a record's first open way out;
`crates/engine/src/step.rs` moves the records; and the host that serves
any definition and calls `step` is `crates/server/src/weave.rs`, and on
Cloudflare `crates/worker/src/host.rs`. Neither host knows a definition
by name: the native host reads it from a file, and a Worker is handed it
as data.
