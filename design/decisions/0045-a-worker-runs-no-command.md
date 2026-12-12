# 0045 — A Worker runs no command

Date: 2026-12-12. Decided by the owner. Supersedes, in part, decision
0015 (point 6, the bullet that a Worker runs each command in a container
started for it, and point 7), decision 0029 (point 2, "a Cloudflare
Worker's container", and point 3, "a container for each command") and
decision 0031 (point 3, "on a Worker"). Adds to decisions 0035 and 0036.

## The owner's words

- "the worker still completely makes sense to me - it's similar to
  running in a browser. really lightweight, very useful"
- "a worker starting a new container (???) for a command? wtf is that?
  no, the worker just plain can't run that weave. deploy fail."
- "you want commands that aren't http, deploy somewhere else (container,
  laptop, etc). same as deploying in a webpage. not going to start up a
  container there are we?"

## Context

Until this decision a Worker ran each state's command in a Cloudflare
container started for that one command, behind a Durable Object of its
own (`crates/worker/src/leaf.rs`, `crates/worker/runner/index.js`), with
rules for what such a container could reach (`git.rs`, `out.rs`,
`WAYS_OUT`) and a guide (`guides/runner-on-cloudflare.md`). It was never
deployed, it ran under `wrangler dev` only where amd64 is native (finding
111), and it made the Worker the most to set up of every place.

Decision 0036 made a leaf a command or a request. A request is made by
the place itself, a Worker with its own `fetch`. So a weave whose every
state's leaf is a request needs nothing a Worker cannot do.

## Decision

1. **A Worker is like a web page: it makes requests and runs no
   command.** It never starts a container.
2. **A Worker runs a weave only when the leaf of every state's command
   (`run`, `take`, `query`) is a request.** A weave with a state that
   runs a command does not start there: it is a construction failure,
   said in one message that names every such state, its verb and its
   command, and says to deploy it to a place that runs commands, a
   container or a laptop. The message is written once, in `stol-host`
   (`threading::commands_refused`), and said in the same words by the
   Worker at its start, by `scripts/deploy <directory> cloudflare` before
   anything is deployed, and by `stol check --host` for a threading that
   is a Worker's.
3. **A threading does not say which place it is for.** `stol check
   --host` takes a threading with a `wrangler.jsonc` beside it as a
   Worker's, as `scripts/deploy` tells the place by the files a directory
   holds. No key is added.
4. **What started a container for a command is removed** from the Worker
   place: the container class and its bindings, what served a container's
   ending, the rules for what a container could reach, the image and the
   guide that were for it alone. A Worker deployed before keeps its
   storage; the migration `v5` deletes the class `CommandObject`.
5. **What the laptop and Fly.io use stays**: a laptop runs a command in
   the threading's `image`, and a Fly.io machine runs the host in the
   weave's image.

## Chosen by the writer

- **Until a leaf can be a request (plan item 29.1), a Worker runs a weave
  with no command.** The check takes every state's command as a command
  today; 29.1 makes it leave out one whose leaf is a request.
- **The contract.** A case that needs a command run as a program is not a
  Worker's: it is marked so (`Case::needs_command`), and the Worker runs
  every other case over the contract's weave without its states that have
  a command. One Worker test proves the contract's own weave is refused,
  every state with a command named.
- **The message's order** is the states' names, as `"<state>: <verb>
  \"<command>\""`, a list's first item standing for the list.

## Consequences

- Plan item 34.1, its brief `design/work/34.1-a-worker-runs-no-command.md`.
- `specs/stol.md` gains `STOL-worker-requests`.
- `examples/issues` is deployed to Fly.io or run on a laptop: its weave
  runs a command, so its `wrangler.jsonc` is removed.
- `crates/worker/wrangler.jsonc` is a Worker's configuration with no
  container and no weave of its own.
- Plan item 29.2 (a Worker makes a leaf's request itself) is what lets a
  Worker run a weave with a request.
