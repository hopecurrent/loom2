# 0027 — What was settled along the way to the first deploy

Date: 2026-12-10. Decided by the owner, or taken under the standing rule
of decision 0025 where said. Supersedes part of decision 0025: points 10
and 11, and the form of a post.

## Decision

1. **Someone outside posts, and that is all they do.** The owner: "if
   someone outside wants to do something, they post, right". Nothing
   outside reaches in and moves a record a loom holds. `take` is a
   command the loom runs; it does not mean a record waiting for someone
   to pick it up. Decision 0025's point 10 described the first draft as
   an issue that "waits to be taken": that was the builder's mistake, and
   it is withdrawn.

2. **A post's body is the record.** The owner: "any reason not to use
   standards?" The seven-field body is gone. The post's own ID is the
   `Idempotency-Key` header, as the IETF draft writes it.

3. **The easy example validates an issue with `jq`.** The owner: "for a
   easy example, let's validate an issue. have it take one in and use a
   tool to check that it follows a format", and "let's do `jq` for this
   simple example." It is `examples/issues/`. CUE and Vale interested the
   owner and are not needed yet.

4. **The deploy button is not in Stoe's repository.** The owner: "not
   sure we need to show people how to deploy things to cloudflare, in
   general, as an example. I can see that button going into a repo that's
   just for a weave, not stoe". Stoe ships `scripts/deploy <directory>`
   and nothing under `.github/` for it. Decision 0025's point 11 is
   superseded.

5. **One repository for each weave.** The owner: "it's gotta be one repo
   per weave or per deployment". A weave deployed more than once uses
   environments in its one repository. The first is
   `hopecurrent/weave-template`, a rehearsal and a starting point, which
   the owner had created.

6. **`./check` may be changed where the rename needs it.** The owner:
   "yes change whatever neeeded".

## Taken without asking, for the owner to see

- A started command tells the host which record it is for. Decision 0019
  had a host know a command only by its number; the events need the
  record's ID as their subject. The command is handed nothing new.
- A command name found in neither the threading nor the `leaves` folder
  is missing, and a loom does not start. It used to be run by the
  machine's own command path. Decision 0017 names only the folder.

## Consequences

- Plan item 23.18 is the script alone. The button is built in the weave
  repository.
