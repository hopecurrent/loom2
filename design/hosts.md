# Where a loom runs

A definition and a host document are the same in every place below. What
differs is the host: what calls `step`, keeps the records, and runs a leaf's
command (decisions 0012, 0013, 0015).

| | the binary on a machine | loom inside a container | a Worker on Cloudflare |
|---|---|---|---|
| you write | host document, your command | host document, your command, a Dockerfile | host document, your command, a Dockerfile, deployment config |
| you start it with | `loom --host runner.json` | `docker run my-image` | `wrangler deploy`, once |
| the host is | the `loom` binary | the same binary, inside the container | a Durable Object |
| records are kept in | a journal file | a journal file inside the container: lost when it stops unless a folder is mounted | the Durable Object's storage |
| work arrives by | a notification, or the fallback poll | the same, while the container is up | a notification wakes the object |
| a command runs in | the machine's shell, or a container the command starts | the container's own shell | a container started for that one effect |
| its answer returns by | its standard output | its standard output | the base image's entry sends its output to the Worker |
| secrets are | in the machine's environment | inside the container | in the Worker, added to requests on the way out |
| outbound network | what the machine allows | what the container allows | off, except hosts the Worker lets through |
| when idle | the process waits | the container waits | nothing exists |

## What the host does when a step produces an effect

The binary, on a machine or inside a container:

1. Finds the command bound to the effect's name in `leaves`.
2. Starts it and writes the effect's record to its standard input.
3. Goes on serving; it does not wait.
4. When the command ends, reads its standard output.
5. Makes that the `<effect>-done` or `<effect>-failed` record and calls `step`
   with it.
6. If the time limit passes first, kills the command and everything it
   started, and calls `step` with `<effect>-failed`.

A Worker:

1. Finds the command bound to the effect's name in `leaves`. The same.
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
   container. The loom's object makes it the same `<effect>-done` or
   `<effect>-failed` record and calls `step` with it. An ending is taken once.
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
