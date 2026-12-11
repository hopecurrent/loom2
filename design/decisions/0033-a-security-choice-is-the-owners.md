# 0033 — A choice that bears on security is the owner's

Date: 2026-12-11. Proposed; not yet decided by the owner. Adds to the
rules for a worker (`design/work/rules-for-a-worker.md`).

## Context

Plan item 26.3 (#233) built the ways out of a Worker's container
(decision 0031, point 3). Its brief did not say what a way out refuses.
The worker that built it chose: which keys `WAYS_OUT` takes, what a
secret not set answers, that any method and any path goes on with the
key, that a plain `http://` address is taken, that a redirect is handed
back as it came. The change merged on a green check. No one but the
worker had read it. Read afterwards, it lets a container reach no address
not named and read no key; four points were left open (#246).

The owner, 2026-12-11, of the worker's choices:

- "this seems awfully scary to me. the workers are making choices that
  impact security?"

Here "worker" is an agent that builds a brief, not the Cloudflare Worker.

## Proposed

1. **A worker does not make a choice that bears on security.** Where its
   brief does not say what is let through, what is refused, who holds a
   key, or what a host shows, the worker stops before building and hands
   the question back, as it does for work bigger than its size.

2. **A change at a boundary waits for a reading before it merges.** A
   brief says so in its frontmatter, `review: security`. Its worker opens
   the pull request and does not set the merge. A reader other than the
   worker reads the change against the brief and the decision; the owner,
   or a reader the owner names, sets the merge.

3. **What counts as a boundary**: what a command's container may reach;
   where a key or a token is read, held or sent; what a host prints or
   records of a secret or an address; who may post a work item or a
   decision to a host.

## Not decided

- Who the reader is: the owner, or a second agent whose findings the
  owner sees.
- Whether changes already merged at a boundary are read again.
