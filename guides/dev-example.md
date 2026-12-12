# The dev example: work done by an agent

[`examples/weaves/dev.stol.json`](../examples/weaves/dev.stol.json) takes a
piece of work, has an agent do it, and checks what came back. Its start,
`queued`, takes `work`; `checking` runs `check`; a piece of work still in
`queued` after thirty minutes is `abandoned`. From the root of the
repository:

```bash
STOL_AGENT='your-agent-command' cargo run --bin stol -- --host examples/dev.json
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

[`scripts/work`](../scripts/work) clones the repository, starts the branch
`work/<id>` from `base`, runs `STOL_AGENT` in the checkout, commits what
it changed, runs each red test, pushes the branch, and prints the record
with the branch, the commit, the files changed and the tests now green.
When the work cannot be done it exits 1, and the record takes `failed`.
[`scripts/check`](../scripts/check) then checks that every red test is
green, that every changed file is under an allowed path, that the branch
merges into `base`, and the checks `STOL_CHECKS` names. Each script's
header says what it reads. They need `git` and `jq`, and the repository
must be one you can push to. `curl localhost:3000/records` shows where the
work stands, and `curl localhost:3000/records/1` its log.

The agent is whatever command you set `STOL_AGENT` to. It is run with
`sh -c` in the checkout, with the brief's text on stdin and its path in
`$STOL_BRIEF`; what it leaves changed is the work. Nothing is bundled and
nothing is assumed about it, so start with something free, a script of
your own. If your agent hangs, the leaf's `limit` ends it: after ten
minutes the host kills the command and everything it started, and the
record takes `failed`.

## The agent runs in a container

The agent, and the building and testing of what it wrote, run in a
container on your machine and not directly on it. To the host the leaf is
still a command with a record on its stdin and one on its stdout.

Build the image once. It takes a few minutes and about 2 GB:

```bash
scripts/build-agent-image
```

It is `stol-agent:local`, from
[`containers/agent/Dockerfile`](../containers/agent/Dockerfile): Debian
with git, jq, curl, a C toolchain, Node, the [pi](https://pi.dev) coding
agent and Rust. Build it again when
[`scripts/work-inside`](../scripts/work-inside) changes: the image holds a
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

`scripts/work` reads these from the environment of the stol's host:

| variable | what it says | when it is left out |
|---|---|---|
| `STOL_WORK_IN` | where the agent runs: `container` or `host` | `container` when docker is running, else `host` |
| `STOL_AGENT` | the command that does the work | in a container, the image's: pi, below. On the host it is required |
| `STOL_AGENT_KEY_VAR` | the name of the variable that holds the agent's model key; it is handed to the container with its value | `OPENROUTER_API_KEY` |
| `STOL_AGENT_IMAGE` | the image | `stol-agent:local` |
| `STOL_WORK_MEMORY`, `STOL_WORK_CPUS`, `STOL_WORK_PIDS` | what the container may use | `4g`, `2`, `512` |
| `STOL_SCRATCH` | where checkouts are made, and removed afterwards | `~/.cache/stol-work` for a container, `$TMPDIR` on the host |

Docker must be able to share the scratch directory with the container.
Under your home directory it can, on Docker Desktop and on colima alike.

The agent the image runs, unless you set `STOL_AGENT`, is pi with a small
model, given the brief as its prompt:

```bash
pi -p --no-session --no-approve --model openrouter/deepseek/deepseek-v4.1-flash-1017 "$(cat)"
```

pi reads its OpenRouter key from `OPENROUTER_API_KEY`, so with that set in
the terminal the stol is started from, `cargo run --bin stol -- --host
examples/dev.json` is all it takes. That agent costs money: each piece of
work is a request to a model you pay for.

To run on your machine instead, with no container and no image, set
`STOL_WORK_IN=host` and `STOL_AGENT`. Then the agent runs as you, in a
checkout under `$TMPDIR`, and can see what you can.
