# Where a loom runs

A definition, and a host document when there is one, are the same in every
place below. What differs is the host: what calls `step`, keeps the records,
and runs a leaf's command (decisions 0012, 0013, 0015). On a machine a loom
with no upstreams needs no host document: `loom <definition.json>` starts it,
and a posted record enters the definition's entry state when it names one
(decision 0017, point 2). With several entry states, a host document says
which.

| | the binary on a machine | loom inside a container | a Worker on Cloudflare |
|---|---|---|---|
| you write | a definition, your commands, a host document when needed | the same, and a Dockerfile | a definition, a host document, your commands, a Dockerfile, deployment config |
| you start it with | `loom dev.json`, or `loom --host runner.json` | `docker run my-image dev.json` | `wrangler deploy --var DEFINITION:…`, once, handed the definition as data |
| the host is | the `loom` binary | the same binary, inside the container | a Durable Object |
| records are kept in | a journal file (`--data`, or `data` in the host document); else memory | a journal file inside the container: lost when it stops unless a folder is mounted | the Durable Object's storage |
| work arrives by | `POST /records`, or a poll of an upstream: now when it notifies, else the fallback poll | the same, while the container is up | the same; a notification wakes the object |
| it serves | `GET /records/{type}?since=`, what it produced, which a downstream polls; `GET /held/{type}`, what it holds, each record in its state | the same | the same |
| a command runs in | the machine's shell, or a container the command starts | the container's own shell | a container started for that one effect |
| its result returns by | its standard output | its standard output | the base image's entry sends its output to the Worker |
| secrets are | in the machine's environment | inside the container | in the Worker, added to requests on the way out |
| outbound network | what the machine allows | what the container allows | off, except hosts the Worker lets through |
| when idle | the process waits | the container waits | nothing exists |

## What the host does when a step produces an effect

The binary, on a machine or inside a container:

1. Finds the effect's command, the first of: the host document's leaf for the
   effect; the run's `sh` in the definition; the file `leaves/<effect>` beside
   the definition (decision 0017). A host with none for an effect does not
   start.
2. Starts it and writes the effect's record to its standard input.
3. Goes on serving; it does not wait.
4. When the command ends, reads its standard output and exit status. One
   printed object is the result it names with `"result"`, or the first the
   run declares; nothing printed, the status picks the result, 0 the first;
   anything else is `<effect>-failed`.
5. Makes that the result's record and calls `step` with it. Where the host
   document binds the result to an entry state it is held there; where it
   binds none, it is only the input to the record that ran the effect, and is
   not kept (decision 0016).
6. If the time limit passes first, kills the command and everything it
   started, and calls `step` with `<effect>-failed`.

A Worker:

1. Finds the effect's command the same way, but `leaves/<effect>` is a path
   in the image's working directory. A Worker cannot look there, so it starts
   anyway, and a missing file fails the effect.
2. Addresses a container object named for the effect's record and hands it the
   command and the record.
3. That object starts a container from the deployment's image, with the
   internet off, and sets an alarm for the time limit.
4. The entry from the base image runs the command with the record on its
   standard input.
5. A request the command makes goes through the Worker, which lets through
   only the allowed hosts and adds the model key or the repository token.
6. When the command ends, the entry sends its output and how it ended to the
   container object, at an address that exists only inside the container.
7. The container object hands that to the loom's object and destroys the
   container. The loom's object makes it the same result's record, or
   `<effect>-failed`, and calls `step` with it. An ending is taken once.
8. If the alarm fires first, the container object destroys the container and
   hands over "out of time" the same way, and `step` is called with
   `<effect>-failed`.

On a Worker the container class and the rules for what may leave the
container are a small piece of JavaScript, because the Rust library for
Workers cannot yet declare them. The loom's host is Rust, as everywhere.

## Choosing

- **Loom inside a container** is the least to set up. It has to stay up to be
  given work, it forgets its records when it stops, and its secrets are
  inside.
- **A Worker** costs nothing when idle and keeps secrets out. It is the most
  to set up: a base image and a deployment config.
- **The binary** is what runs on your own machine, and is the same code as
  loom inside a container.
