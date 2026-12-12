# The runner on Cloudflare

> **The runner stoe is gone (plan item 22.19, 2026-12-10).** The examples
> are one stoe now, `dev`: its start, `queued`, takes `work`, and
> `checking` runs `check`. On a Worker each of the two commands runs in a
> container that exists only while it runs, as
> [`crates/worker/wrangler.jsonc`](../crates/worker/wrangler.jsonc) sets it
> up. The runner's threading, its weave and its Worker
> configuration (`examples/runner.json`,
> `examples/weaves/runner.json`, `crates/worker/wrangler.runner.jsonc`),
> which the rest of this guide names, are gone with it. This guide is
> rewritten for `dev` in plan item 22.26; until then, read what follows
> for how a container is reached and what it costs, and not for the steps.

This guide takes the runner stoe from your machine to a Cloudflare Worker,
where each piece of work is done in a container that exists only while the
work runs. Nothing exists, and nothing is billed, between pieces of work.

[`design/hosts.md`](../design/hosts.md) sets this beside the other places a
stoe runs, and says step by step what the Worker does with an effect.

## Where it stands

It has been built and run on one machine, under `wrangler dev`, with local
containers. **It has not been deployed.** On 2026-12-08 the local run showed:

- a work item went to `done` with the runner on the Worker and its command in
  a container, and the branch was in the git host;
- one run with a real agent (pi, with a small DeepSeek model) finished in
  about 20 seconds;
- inside the container there was no repository token, and only a placeholder
  where the model key goes; the git host saw the real token on every request;
- other hosts could not be reached, and another repository, a push to `main`
  and a push of a tag were each refused;
- a command that ran past a 25 second limit was killed and reported failed;
- the same threading was read unchanged by the Worker and by the binary.

Not yet shown: the deploy itself, how long a container takes to start on
Cloudflare, and the image being built and pushed to Cloudflare's registry.

**Before you deploy:** a stoe does not yet check who sent it a record. A
runner on the open internet starts a container for anyone who posts a lease to
it. Hold the deploy until that is in place, or keep the address private.

## What you need

- A Cloudflare account on the Workers Paid plan ($5 a month). Containers are
  not on the free plan.
- Docker running, with buildx. `wrangler deploy` builds the image and pushes
  it.
- A model API key. The configuration is written for OpenRouter.
- A repository token that may read and write the repositories worked on. For
  GitHub, a fine-grained token with read and write on Contents, for those
  repositories only.
- A dev stoe the runner can reach, and that can reach the runner.

## How it works

Nothing is added to a threading for it. The Worker reads the document
the native host reads, `examples/runner.json` key
for key, and a leaf is still a command:

```json
"leaves": {
  "work": {
    "command": "scripts/work",
    "limit": "10m",
    "results": { "worked": "reported", "work-failed": "failed" }
  }
}
```

The two hosts differ only in where they run a command. The native host runs
it in a shell of its own. A Worker has no shell, so it runs it in a
container: one for each effect envelope, started when the step produces the
effect and destroyed when the command ends or its `limit` passes. The
contract is the same one: the effect envelope on stdin, and on stdout one
JSON object naming one of the results the run declares, or nothing, when
the exit status picks the result, 0 the first. Anything else is a failure
whose reason is the end of stderr. The runner's run declares one result,
`worked`, which `scripts/work` names; the result is the same arrival,
`worked` or `work-failed`, with the same ID, so it is taken once. An
effect the threading gives no command for runs `leaves/<effect>` in
the image's working directory, as the native host runs it beside the
weave.

Which image the command runs in belongs to the deployment and is said in
the Worker's configuration, not in the threading or the weave.
There are two images:

- **The base image**, [`containers/command/Dockerfile`](../containers/command/Dockerfile),
  is stoe's. It is Debian with curl and one script,
  [`stoe-command`](../containers/command/stoe-command), as its entry. The
  entry asks the Worker for the command line and the envelope, runs
  `sh -c <command>` in the image's working directory, and sends back the
  status, stdout and the end of stderr. Build it once, for linux/amd64,
  which wrangler builds your image for:

  ```bash
  STOE_PLATFORM=linux/amd64 scripts/build-command-image
  ```

  Without `STOE_PLATFORM` it is built for the machine's own platform. On
  a machine that is not amd64, an amd64 build is emulated: build it where
  amd64 is native, in a pipeline.

- **Your image** starts `FROM stoe-command:local` and adds what your
  commands need. It holds nothing else of stoe's.
  [`containers/runner/Dockerfile`](../containers/runner/Dockerfile) is the
  runner's, as a worked example: git, jq, a C toolchain, Node, pi and Rust,
  and `scripts/work` where the threading says it is. In a container
  `scripts/work` does both parts of the work itself: it clones over HTTPS,
  runs the agent and the tests, and pushes.

## Try it on your machine first

After `scripts/build-command-image`, this in `crates/worker` runs the
Worker and its containers on your machine, with docker and no
Cloudflare account. The Worker knows no weave by name: it is handed
the runner's, the file
`examples/weaves/runner.json`,
as the variable `WEAVE`.

```bash
npx wrangler dev --config wrangler.runner.jsonc \
  --var "WEAVE:$(cat ../../examples/weaves/runner.json)"
```

The first start builds the runner's image, which takes a few minutes.
Secrets for it go in a `.dev.vars` file beside the configuration, which git
ignores:

```
MODEL_KEY=your OpenRouter key
GIT_TOKEN=your repository token
```

## Deploy

1. Build the base image for linux/amd64, if you have not:
   `STOE_PLATFORM=linux/amd64 scripts/build-command-image`.
2. In `crates/worker/wrangler.runner.jsonc`
   set `ENDPOINT` to the address the Worker will have, and in `HOST` the
   dev stoe's address, twice. Give the dev stoe this Worker's address as an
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
4. Deploy, handing the Worker the runner's weave:

   ```bash
   npx wrangler deploy --config wrangler.runner.jsonc \
     --var "WEAVE:$(cat ../../examples/weaves/runner.json)"
   ```

   Hand it each time you deploy: a deploy without `WEAVE` leaves a
   Worker that replies to no request.

   If `secret put` says there is no Worker yet, deploy first and put the
   secrets after.

The work item's `repository` must be an HTTPS address on `GIT_ORIGIN`, as
`https://github.com/you/thing.git`.

## Check that it works

1. Ask the Worker for its manifest. It should name `runner`:

   ```bash
   curl https://your-runner-address/.well-known/stoe.json
   ```

2. Post a work item to the dev stoe, as in the README's "Run it yourself",
   with `repository` set to an HTTPS address on the git host.
3. Ask the dev stoe where the work stands. It should reach `done`, and the
   repository should have a `work/<id>` branch:

   ```bash
   curl https://your-dev-address/held/work-item
   ```

If the work item stays `leased`, ask the runner for `work-failed` records;
each carries the reason:

```bash
curl https://your-runner-address/held/work-failed
```

## What a container can reach

A container is started with the internet off. Three addresses are replied to,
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
  ([`crates/worker/src/git.rs`](../crates/worker/src/git.rs)).

A request to anything else, but the ways out the deployment names
([below](#what-a-command-may-reach)), fails. That includes package registries: work
whose build downloads something will fail until that host is allowed in
[`crates/worker/runner/index.js`](../crates/worker/runner/index.js).

Two limits to know. The agent runs in the same container as the command,
so it can push to a `work/` branch of that repository itself, and it can
say the command has ended before it has; the dev stoe's gate and the ci
stoe check what comes back, and the runner's word is not trusted for more
than that. And a start that is lost because the Worker was dropped between
the step and the container is not made again: the lease runs out and the
work is leased again.

## What a command may reach

Beside the model API and the git host, the deployment may name more ways
out, in the Worker's variable `WAYS_OUT` (decision 0031, point 3). A
command reaches clickhouse-loom this way. Each way out is an origin that
exists only inside the container, the name of the secret that holds the
address it leads to, and the name of the secret that holds its key:

```jsonc
"WAYS_OUT": "[{ \"at\": \"http://memory.stoe.internal\", \"to\": \"CLICKHOUSE_LOOM_URL\", \"bearer\": \"CLICKHOUSE_LOOM_TOKEN\" }]",
"CONTAINER_ENV": "{ \"CLICKHOUSE_LOOM_URL\": \"http://memory.stoe.internal\", \"CLICKHOUSE_LOOM_TOKEN\": \"added-on-the-way-out\" }"
```

A request the command sends to `http://memory.stoe.internal` goes on to the
address `CLICKHOUSE_LOOM_URL` holds, the same method, path, query and
body, with `Authorization: Bearer <CLICKHOUSE_LOOM_TOKEN>` in place of
what it carried. The address and the key are the Worker's secrets, and
are written nowhere and are not in the container:

```bash
npx wrangler secret put CLICKHOUSE_LOOM_URL
npx wrangler secret put CLICKHOUSE_LOOM_TOKEN
```

Under `wrangler dev` they go in `.dev.vars` beside the others. A way out
whose secret is not set answers 502 and names the secret; a list that
cannot be read stops each container's start and says what is wrong
([`crates/worker/src/out.rs`](../crates/worker/src/out.rs)).

Three limits hold the key and the address in:

- **Only `https://`.** A secret that holds a plain `http://` address
  answers 502 and names the secret, so the key never travels in the clear.
  `http://` is taken only to `localhost`, `127.0.0.1` or `[::1]`, a
  stand-in under `wrangler dev`.
- **The path stays under the address's.** With a path in the address
  (`https://host/prefix`), a request whose path has a `..` part, read after
  its `%` escapes are decoded (`%2e%2e`, `..%2f`), answers 403 and nothing
  is sent. A doubled slash goes on as written: it stays under the path.
- **A redirect is not followed**, and the answer's `Location` is not handed
  back to the container, as it may show the address.

Any method and any path under the address go on with the key: what a key
may do is the key's to limit, at the server that issued it, and the Worker
forwards.

## What a piece of work costs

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

## Why part of it is JavaScript

The stoe and its host are Rust, the same crate as before. The class that
owns a container, and its ways out, are about 350 lines of JavaScript
in [`crates/worker/runner/index.js`](../crates/worker/runner/index.js):
workers-rs 0.9 can start and destroy a container but cannot intercept what
it sends out, and cannot export the kind of class an intercept is handed.
What is decided, which requests are allowed and what an ending comes to, is
Rust and is tested; the JavaScript calls the platform in order and has no
tests of its own.
