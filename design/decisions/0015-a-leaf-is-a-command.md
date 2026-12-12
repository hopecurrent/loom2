# 0015 — A leaf is a command, and where it runs is the host's business

Date: 2026-12-08. Decided by the owner. Superseded in part by decisions 0016,
0017 and 0018. Superseded in part by decision 0045, where it gives a Worker a
container for a command.

## Decision

1. **An adapter is a loom.** Something that does work for a weave is reached
   the way any loom is: by address, through records. There is no plugin
   system.
2. **A leaf is where a loom touches something that is not a loom.** The
   definition names an effect; the host binds that name to a leaf. A leaf is
   a command, with a time limit and the entry states its results arrive in.
   Narrowed by decisions 0016, point 6, and 0017, point 1: the host need not
   bind it, the command may be the run's `sh` or `leaves/<effect>`, and the
   entry states of its results (`results`) are optional.
3. **A leaf's contract is one record in, one record out.** The effect's
   record is given to the command on standard input. What the command writes
   on standard output is its result. Any other ending is a failure with a
   reason. A leaf may run twice; its result is a claim (decision 0010).
   Narrowed by decision 0017, point 3: a command that prints nothing gives the
   result its exit status picks.
4. **The result comes back as an arrival**, through the same `step` as any
   other record. It is a record of its own (decision 0014), and failure is a
   different record type that arrives in a different entry state.
   Narrowed by decision 0016, points 2 and 6: a condition reads it as
   `failed(effect)`, and with no entry state bound it is the input, not kept.
5. **Nothing in loom's syntax says where a command runs.** There is no
   container kind of leaf and no image named in a host document. The same
   host document runs on every host.
6. **Each host runs a command where it can:**
   - the binary runs it in its own shell. A command that wants a container
     starts one itself;
   - a Worker has no shell, so it runs each command in a container started
     for that one effect and gone afterwards. Which image is named in the
     deployment, not in the host document.
7. **On a Worker the container holds no secret and has no open network.** It
   reaches only the hosts the Worker lets through, and the Worker adds the
   credential on the way out.

## Why

The owner wants loom to be declarative all the way down and easy to start
with: "if that's easy for the user, then they can use a shell command as an
effect." A command is the lowest thing everyone already has. Keeping where it
runs out of the syntax means one host document works on a laptop, in a
container and on Cloudflare, and the elastic shape costs the user nothing to
write.

## Consequences

- A loom on a Worker has one image for all its commands. A way to name an
  image for one leaf can be added later without breaking anything written
  before; it is not needed now.
- A base image carries the small entry that takes the command and the record
  from the Worker and hands back what the command wrote. A user's image
  starts from it and holds nothing else of loom's.
- An HTTP kind of leaf is still open. It was agreed in talk and is not built.
- [`design/hosts.md`](../hosts.md) sets the three places a loom runs side by
  side.
