# 0029 — Where a weave's tools live, and where Stoe runs

Date: 2026-12-10. Decided by the owner. Adds to decision 0027, which
stands: it adds Fly.io beside Cloudflare, and a pipeline in a weave's
repository. Superseded in part by decision 0045, where it gives a Worker a
container for a command.

## Context

The easy example's one command, `validate`, needs `jq`. On a laptop the
host ran it with whatever the machine had, and the README said to install
`jq`. On a Worker it ran in a container built from
`examples/issues/Dockerfile`, which installs `jq` itself. So the same
command found its tools in two places, and one of them was a person
typing `brew install`. Decision 0027 named only the Cloudflare Worker as
where Stoe is deployed.

The owner, 2026-12-10:

- "all these brew installs need to be in the dependencies script, etc.
  asking me to install just means it will fail where we need it. this
  needs to be part of the container, etc."
- "something missed the spec on the deployment - these are going to run
  in fly.io or cloudflare workers, stuff like that"
- "come up with a plan for that dependency mgmt. i'm not doing anything
  more by hand. gh sure, but not actual tools we need in the weaves"
- Asked whether to brief and start the laptop loom running a weave's
  commands in the weave's image, CI building and publishing that image,
  a Fly.io deploy, and the weave template carrying them, with the
  `.github/` workflow in the weave repositories and a new decision for
  Fly.io: "Yes, start them".

## Decision

1. **A weave's tools live in one place: the weave's container image.** It
   is built from a `Dockerfile` in the weave's repository, and each tool
   in it is at a pinned version. No tool a weave's command calls is
   installed on a host by hand.

2. **Every place a weave's commands run uses that image**: a laptop, the
   pipeline of the weave's repository, a Cloudflare Worker's container,
   and a Fly.io machine. A command that runs on one of them and not the
   others, because a tool was found on the machine, is a fault.

3. **Stoe runs in two places.** On Cloudflare, as decision 0027 has it:
   a Worker, its Durable Object, and a container for each command. And on
   Fly.io: one image that holds the laptop host and the weave's tools,
   with a volume for the journal, the token as a secret, and `GET /health`
   as the machine's health check. On a Fly.io machine the host runs each
   command in the image it is itself in, so the commands find the same
   tools as everywhere else.

   Decision 0027 stands. Its one-script rule holds for Fly.io too:
   `scripts/deploy <directory>` is still the one way in, and there is no
   second script. How it tells which place to deploy to is for the
   builder's brief to settle. Proposed: by the file the directory holds,
   `wrangler.jsonc` for Cloudflare and `fly.toml` for Fly.io; a directory
   that holds both is told which by a second argument, `cloudflare` or
   `fly`, and refuses to guess without one.

4. **A weave's repository builds its image in its pipeline**, runs its
   tests inside that image, and publishes it tagged by the commit it was
   built from. A deploy uses that published image and builds nothing
   else. The pipeline file under `.github/` in a weave's repository is
   allowed by this decision. Stoe's own `.github/` stays untouched, as
   decision 0027 says.

5. **What stays by hand is done once for each machine or account**:
   signing in to GitHub, Docker itself, and the Cloudflare and Fly.io
   secrets. Nothing else.

## What it changes

Where the code today contradicts a point:

- **A laptop runs a command with the machine's tools** (points 1 and 2).
  The laptop host runs a state's command with `sh -c`, or the file
  `leaves/<name>` beside the draft, on the machine itself
  (`crates/server/src/command.rs`). `examples/issues/README.md` says
  `validate` needs `jq` and that the machine must have it. A threading's
  leaf may name `docker run …` as its command, but that runs only the
  leaves that say so, a name found in `leaves/` still runs on the
  machine, and a command killed at its limit kills the `docker` client
  and leaves the container running. Plan item 23.21 makes the threading
  say the image once.
- **The laptop image cannot run a command** (point 3). The root
  `Dockerfile` is distroless: it holds the binary and no shell, so a
  state's command cannot run in it, and it holds none of a weave's
  tools. Plan item 23.22 builds the one image Fly.io runs.
- **Nothing builds or publishes a weave's image in a pipeline** (point
  4). `examples/issues/Dockerfile` is built by `wrangler dev` on a
  laptop, from the base image `loom-command:local`, which only
  `scripts/build-command-image` makes and nothing publishes. `jq` there
  is the version Debian hands out that day, not a pinned one.
- **Deploying names only Cloudflare** (point 3). Plan item 23.18, the
  deploy script, is written for wrangler alone.

## What it supersedes, and what it leaves standing

Nothing is superseded. Decision 0027 stands whole: someone outside only
posts, one repository for each weave, the deploy button in the weave's
repository, `scripts/deploy <directory>`, and nothing under Stoe's
`.github/`. Decision 0025's standing rule holds: where the field has a
standard, Stoe uses it (an OCI image, a `Dockerfile`, `fly.toml`, a
GitHub Actions workflow).

## Consequences

- Plan item 23.21: on a laptop, the loom runs a state's command in the
  weave's image when the threading says so.
- Plan item 23.22: Stoe runs on Fly.io, proven by running its image on a
  laptop the way Fly.io would. A real `fly deploy` waits on the owner's
  Fly.io secret.
- Plan item 23.18 deploys to either place, as point 3 proposes.
- The weave repositories (`hopecurrent/weave-template` first) carry the
  `Dockerfile`, the pipeline under `.github/`, and `fly.toml` or
  `wrangler.jsonc`. That work is in those repositories, not here.
- The sweep of names (23.16) carries whatever 23.21 and 23.22 add that
  says `loom`.
