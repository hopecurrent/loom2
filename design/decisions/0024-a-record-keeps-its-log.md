# 0024 — A record keeps its log

Date: 2026-12-10. Decided by the owner. Adds to decision 0023, point 7.

Kubernetes is hated for burying the reason a thing failed: the status
names the symptom, and the cause is in another place that is soon
emptied. Stoe was to keep the last exit status and the end of stderr with
the record. The owner went further.

## Decision

1. **Every command's exit status and stderr stay with the record.** The
   owner: "we need to keep all exit status and stderr with the record
   then. it's whole 'log' stays with it". The log is every command the
   record was handed to, in order, not only the last.

## Read without asking

- The log is one of Stoe's own facts of a record (decision 0023, point
  7). It sits beside the record, and a command does not write it.
- The log goes when the record goes.
- This is not a list of events. Stoe still keeps none (decision 0023,
  point 3): the log is one record's own history, kept with it.

## Not decided

- Whether one command's stderr is kept whole or to a limit. A command may
  write a great deal, and a store has a limit on the size of what it
  holds.
- Whether a record's moves with no command, by `when` or `after`, are in
  its log.
- Where the log is served: with the record at `GET /held`, or asked for
  on its own.

## Consequences

- Stoe's facts beside the record (the notes' item I) is needed before
  this can be built, and so comes sooner than "later".
