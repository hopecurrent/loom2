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

Four things can fail, and each is answered differently. **Input** goes back
to the caller: the record is not accepted, and the response carries the
gate's own message. An **upstream** is retried: the cursor stays where it
was, so nothing is skipped and nothing is invented. A **local** failure
(the store) fails the step, and the transition is not
committed. A **construction** failure stops the process: a loom either
starts valid, or does not start.

Nothing fails quietly. There is no fifth answer that means "nothing
happened".

## Quick start

```bash
cargo test --workspace       # 91 tests, all passing
cargo clippy --workspace --all-targets -- -D warnings
cargo run --bin loom -- --loom dev --port 3000   # /.well-known/loom.json
```

## Run it yourself

Three looms on one machine do a piece of work from start to finish: `dev`
hands the work out and gates what comes back, `runner` has the work done,
and `ci` admits the result. Each has a host document under
[`examples/`](examples), and one command starts it. Start each in its own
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
  "loom": "runner",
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
      "done": "reported",
      "failed": "failed"
    }
  }
}
```

`loom` is the definition: a built-in name, or the path of a definition
written as JSON. `data` is the file its records are kept in, and `leaves`
binds each effect the definition names to the command that carries it out,
with a time limit. A key the document does not know is an error.

A loom notifies its downstreams, and a notified host polls that upstream.
`notify` lists the address of each loom that has this one as an upstream.
When a step produces records, the host sends each of them `POST /notify`
with `{"from": "<its own address>"}`: it says "I have something new" and
carries no record. A host that is notified polls the upstream the
notification is from, at once, when that address is one of its
`upstreams`; from any other address it does nothing, and every notification
is answered 204 either way. The records still travel by the poll. A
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
source too: `done` and `failed` are the entry states of what its command
answers. There is no default. A record from a source and of a type the
document binds to nothing is refused, with the reason, and a binding to a
state the definition does not name as an entry state stops the host
starting. So the same definition runs anywhere: move a loom and only the
addresses in the host documents change.

Some flags say one of these things too (`--loom`, `--port`, `--data`,
`--poll-ms`, `--run`), and a flag given beside `--host` stands over the
document: `--port 4002` moves this runner and changes nothing else. No
flag binds a source to an entry state, or lists whom to notify: that is
said in a host document.

Then post a work item to the dev loom:

```bash
curl -X POST http://localhost:3000/records -H 'content-type: application/json' -d '{
  "id": "wi-1", "type": "work-item", "schemaVersion": 1,
  "producedBy": "me", "producedAt": 1, "dependsOn": [],
  "record": {
    "id": "wi-1", "kind": "fix",
    "repository": "/path/to/your/repository.git",
    "base": "the commit to start from",
    "brief_path": "briefs/wi-1.md",
    "red_tests": ["./check"],
    "allowed_paths": ["src/"]
  }
}'
```

`curl http://localhost:3000/records/work-item` shows where it stands, and
`curl http://localhost:3000/records/candidate` shows the commit once the
work has passed the gate. What the runner sends back is a record of its
own on the dev loom, at `/records/work-result`, and so is the ci loom's
answer, at `/records/admission`: the work item hears of each, and nothing
is copied onto it. Each loom keeps its records in a `.journal` file
in this directory, so stopping one loses nothing; delete the three files
to start again from nothing.

The `work` leaf tells the runner's host which command does the work.
[`scripts/work`](scripts/work) clones the repository, starts the
branch `work/<id>` from `base`, runs `LOOM_AGENT` in the checkout, commits
what it changed, runs each red test, and pushes the branch. What it prints
is the whole result: the branch, the commit, the tests that are green, the
files that changed, and the work item's ID, repository, red tests and
allowed paths said again. It needs `git` and `jq`, and the repository must
be one you can push to. When docker is running, the agent and the tests
run in a container, which needs an image built once:
[the agent runs in a container](#the-agent-runs-in-a-container).

The agent is whatever command you set `LOOM_AGENT` to. It is run with
`sh -c` in the checkout, with the brief's text on stdin and its path in
`$LOOM_BRIEF`; what it leaves changed is the work. Nothing is bundled and
nothing is assumed about it, so start with something free, a script of
your own. The dev loom's lease is thirty minutes. Work that fails, or comes
back with a red test still red or a file changed outside the allowed
paths, does not answer the work item: its lease runs out and it is leased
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
| `LOOM_WORK_IN` | where the agent runs: `container` or `host` | `container` when docker answers, else `host` |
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

The runner loom can be hosted on a Cloudflare Worker, and then each piece
of work is done in a container that exists only while the work runs. It has
been built and run locally, under `wrangler dev`. It has not been deployed.

Nothing is added to a host document for it. The Worker reads the document
the native host reads, [`examples/runner.json`](examples/runner.json) key
for key, and a leaf is still a command:

```json
"leaves": {
  "work": { "command": "scripts/work", "limit": "10m", "done": "reported", "failed": "failed" }
}
```

The two hosts differ only in where they run a command. The native host runs
it in a shell of its own. A Worker has no shell, so it runs it in a
container: one for each effect envelope, started when the step produces the
effect and destroyed when the command ends or its `limit` passes. The
contract is the same one: the effect envelope on stdin, one JSON object on
stdout, and a status other than 0 or anything else printed is a failure
whose reason is the end of stderr. The answer is the same arrival,
`work-done` or `work-failed`, with the same ID, so it is taken once.

Which image the command runs in belongs to the deployment and is said in
the Worker's configuration, not in the host document or the definition.
There are two images:

- **The base image**, [`containers/command/Dockerfile`](containers/command/Dockerfile),
  is loom's. It is Debian with curl and one script,
  [`loom-command`](containers/command/loom-command), as its entry. The
  entry asks the Worker for the command line and the envelope, runs
  `sh -c <command>` in the image's working directory, and sends back the
  status, stdout and the end of stderr. Build it once:

  ```bash
  scripts/build-command-image
  ```

- **Your image** starts `FROM loom-command:local` and adds what your
  commands need. It holds nothing else of loom's.
  [`containers/runner/Dockerfile`](containers/runner/Dockerfile) is the
  runner's, as a worked example: git, jq, a C toolchain, Node, pi and Rust,
  and `scripts/work` where the host document says it is. In a container
  `scripts/work` does both parts of the work itself: it clones over HTTPS,
  runs the agent and the tests, and pushes.

### What a container can reach

A container is started with the internet off. Three addresses are answered,
each by the Worker:

- its host, at a name that exists only inside the container, for the
  command and its ending;
- the model API (`MODEL_ORIGIN`). The request goes on with the model key
  added. The key is the Worker's secret and is never in the container: the
  agent will not start with no key, so the variable it reads holds a
  placeholder (`CONTAINER_ENV`);
- the git host (`GIT_ORIGIN`). A fetch of the repository the lease names,
  or a push to that repository's `work/` branches, goes on with the
  repository token added. Any other repository, any other branch or a tag,
  and any other request are refused
  ([`crates/worker/src/git.rs`](crates/worker/src/git.rs)).

A request to anything else fails. That includes package registries: work
whose build downloads something will fail until that host is allowed in
[`crates/worker/runner/index.js`](crates/worker/runner/index.js).

Two limits to know. The agent runs in the same container as the command,
so it can push to a `work/` branch of that repository itself, and it can
say the command has ended before it has; the dev loom's gate and the ci
loom check what comes back, and the runner's word is not trusted for more
than that. And a start that is lost because the Worker was dropped between
the step and the container is not made again: the lease runs out and the
work is leased again.

### Why part of it is JavaScript

The loom and its host are Rust, the same crate as before. The class that
owns a container, and the three ways out, are about 300 lines of JavaScript
in [`crates/worker/runner/index.js`](crates/worker/runner/index.js):
workers-rs 0.9 can start and destroy a container but cannot intercept what
it sends out, and cannot export the kind of class an intercept is handed.
What is decided, which requests are allowed and what an ending comes to, is
Rust and is tested; the JavaScript calls the platform in order and has no
tests of its own.

### Deploying it

You need the Workers Paid plan ($5 a month): containers are not on the free
plan. You also need docker running, with buildx, because `wrangler deploy`
builds the image and pushes it.

1. Build the base image, if you have not: `scripts/build-command-image`.
2. In [`crates/worker/wrangler.runner.jsonc`](crates/worker/wrangler.runner.jsonc)
   set `ENDPOINT` to the address the Worker will have, and in `HOST` the
   dev loom's address, twice. Give the dev loom this Worker's address as an
   upstream for `work-result`, and in its `notify`.
3. Log in, and put the two secrets:

   ```bash
   cd crates/worker
   npx wrangler login
   npx wrangler secret put MODEL_KEY --config wrangler.runner.jsonc
   npx wrangler secret put GIT_TOKEN --config wrangler.runner.jsonc
   ```

   `MODEL_KEY` is the OpenRouter key. `GIT_TOKEN` is a token that may read
   and write the repositories worked on; for GitHub, a fine-grained token
   with read and write on Contents, for those repositories only.
4. Deploy:

   ```bash
   npx wrangler deploy --config wrangler.runner.jsonc
   ```

   If `secret put` says there is no Worker yet, deploy first and put the
   secrets after.

The work item's `repository` must be an HTTPS address on `GIT_ORIGIN`, as
`https://github.com/you/thing.git`.

### What a piece of work costs

A container is billed for each 10 ms it runs, and nothing while there is
none. The configuration asks for `standard-2`: 1 vCPU, 6 GiB of memory,
12 GB of disk. One minute of it is, at most:

| | used in a minute | price | cost |
|---|---|---|---|
| memory | 360 GiB-seconds | $0.0000025 a GiB-second | $0.0009 |
| CPU, only while it is used | up to 60 vCPU-seconds | $0.000020 a vCPU-second | $0.0012 |
| disk | 720 GB-seconds | $0.00000007 a GB-second | $0.00005 |

About a fifth of a cent, before the plan's included 25 GiB-hours, 375
vCPU-minutes and 200 GB-hours a month, which cover roughly 250 such
minutes. The Worker's requests and its Durable Objects are billed as
Workers are, and the model is billed by its provider. These are
Cloudflare's published prices on 2026-12-08.

### Trying it locally

After `scripts/build-command-image`,
`npx wrangler dev --config wrangler.runner.jsonc` in `crates/worker` runs
the Worker and its containers on your machine, with docker and no
Cloudflare account. The first start builds the runner's image, which takes
a few minutes. Secrets for it go in a `.dev.vars` file beside the
configuration, which git ignores:

```
MODEL_KEY=your OpenRouter key
GIT_TOKEN=your repository token
```

## A loom is data

The three looms above are built in, and each is also written out as one
JSON document under [`examples/definitions/`](examples/definitions): its
states, each with its ways out in order, its entry states, what it
consumes, and what it produces. This is the ci loom, whole:

```json
{
  "loom": "ci",
  "gate": "merge, type, and lint checks green",
  "entries": ["queued"],
  "states": {
    "queued": [{ "go": "testing" }],
    "testing": [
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
      { "otherwise": true, "go": "rejected" }
    ]
  },
  "consumes": ["candidate"],
  "produces": [
    { "record": "admission", "on_entering": "admitted" },
    { "record": "rejection", "on_entering": "rejected" }
  ]
}
```

A host serves a definition file as it serves a built-in one: put its path
where the name goes, `"loom": "examples/definitions/ci.json"`. Nothing is
compiled for it, and no Rust type describes its record: the record is the
JSON that arrived. A loom of your own is a file like this one and a host
document that names it.

## How it is built

The engine is a table-driven state machine. Write a table of legal
transitions, each behind the rule that opens it, and connect an adapter
for storage and communication. Both are swappable. Each step the engine
tries each record that is due against its table and takes the one
transition whose rule passes; nothing else has to say what to try next.

That is the whole specification: the tables in `crates/server/src/domains/`
say what each loom allows, `crates/core/src/walk.rs` enforces it,
`crates/engine/src/step.rs` moves the records, and
`crates/server/src/weave.rs` is the host that serves any of them and
calls `step`. The same tables, as data, are the documents in
`examples/definitions/`; a test holds the two to the letter.
