# 0031 — No address of a server in the source

Date: 2026-12-11. Decided by the owner. Adds to decisions 0025 and 0029,
which stand. Superseded in part by decision 0045, where it gives a Worker a
container for a command.

## Context

Decision 0025 says a secret is never written in a threading: where one is
needed, the threading names an environment variable, `{ "env": "NAME" }`.
That holds for the token and for an adapter's headers. An adapter's `url`
is still written out, so the address of the ClickHouse Cloud service the
events go to would sit in a weave's repository.

The design loop weave's commands are to write and read memories on
clickhouse-loom (ClickHouse/loom, a memory server; it shares a name with
nothing here). It is one server for many weaves. A command reaches it with
an address and a key, both read from the command's environment. Read from
the code on 2026-12-11:

- On Fly.io the host hands its whole environment to each command, and the
  machine has the internet. A command reaches the server.
- On a Worker a command's container is started with the internet off
  (`crates/worker/runner/index.js`). It reaches the model API and the git
  host, each through the Worker, which adds the key on the way out. It
  reaches nothing else.
- On a laptop, with the threading's `image` (plan item 23.21), a command
  runs under `docker run`, which is handed none of the host's variables.

The owner, 2026-12-11:

- "feeling ideally no server urls in the source, and therefore not in the
  threading. i wouldn't want my servers visible at least, it doesn't help
  secure them even though they should be safe, less people tampering the
  better"
- Of a command in a Worker's container not reaching clickhouse-loom: "fix
  cloudflare we need ch-loom ther too"
- Of a laptop's container being handed no variable: "fix laptop docker"

## Decision

1. **No address of one of the owner's servers is written in the source.**
   Not in a threading, a weave, a `wrangler.jsonc`, a `fly.toml` or a
   script. An address is held where a secret is held, and named where it
   is needed.

2. **A threading names an address as it names a secret.** Where it holds
   an address, it may hold `{ "env": "NAME" }` in its place. Today that is
   an adapter's `url`. A host never prints an address it read this way: it
   says the variable's name.

3. **A command reaches clickhouse-loom wherever Stoe runs**: on a Worker,
   on a Fly.io machine and on a laptop. A command that reaches it in one
   place and not another is a fault, as decision 0029, point 2, says of a
   weave's tools.

4. **On a laptop, a command's container is handed the variables the
   threading names.** The threading names them; their values are the
   host's own, and are never written.

## Proposed, for the briefs to settle

How each point is built is not the owner's words. Proposed:

- **Point 2.** `"url": { "env": "CLICKHOUSE_URL" }`, read as a header's
  value is read: on a Worker a secret, or else a variable. A variable
  named and not set refuses the start, as a header's does.
- **Point 3, on a Worker.** The deployment lists the ways out of a
  container, beside `CONTAINER_ENV`. Each is an origin that exists only
  inside the container, the name of the secret that holds the address it
  leads to, and the name of the secret that holds the key. The Worker
  sends a request to that origin on to the address, with the key added.
  The container holds a placeholder for the key and the inside origin for
  the address: neither the address nor the key is in it. The model API and
  the git host stay as they are.
- **Point 4.** A threading key, `variables`, a list of names. With
  `image`, each one that is set is passed with `docker run -e NAME`, which
  takes the value from the host's environment and not from the command
  line. Without `image`, nothing changes: the command is the host's child
  and has its environment already.
- **A Fly.io app's name is an address** (`<app>.fly.dev`). `scripts/deploy`
  (plan item 23.18, not built) takes it from a variable, `FLY_APP`, and a
  weave's `fly.toml` names none. The example's placeholder,
  `stoe-issues-change-me`, is no one's server and stays.

## What it supersedes, and what it leaves standing

Nothing is superseded. Decision 0025's rule for a secret is widened to an
address. `adapters/README.md` shows an adapter's `url` written out; it
changes with plan item 26.1.

## Consequences

- Plan item 26.1: an adapter's address may be read from a variable.
- Plan item 26.2: on a laptop, a command's container is handed the
  variables the threading names.
- Plan item 26.3: on a Worker, a command's container reaches the addresses
  the deployment names, through the Worker.
- Plan item 23.18 takes a Fly.io app's name from `FLY_APP`.
- The names the design loop weave reads are `CLICKHOUSE_LOOM_URL` and
  `CLICKHOUSE_LOOM_TOKEN`; an adapter's are `CLICKHOUSE_URL` and
  `CLICKHOUSE_KEY`. They are set in `hopecurrent/infra`, not here.
