# 0039 — An event carries fields of its record

Date: 2026-12-11. **Proposed. Not decided.** The owner agreed to the two
things under "Agreed in the session" as they were said. Everything under
"Proposed" is the writer's shape for them, and the owner has not read it.
Would add to decisions 0025 and 0037, which stand.

## Context

Read from the tree on 2026-12-11:

- An event is a CloudEvent about one record. There are six types, and
  `data` holds what applies of `from`, `to`, `reason`, `message`,
  `command`, `exit`, `stderr`, `duration_ms` (decision 0025). Nothing in
  an event comes from the record's own fields, or from what a command
  answered.
- What a command answers already comes back to the weave: `take` replaces
  the record with it, and `query` hands it to the conditions of the ways
  out (`cue/weavecode.cue`). A leaf that is a request answers the same
  way (decision 0036).
- A condition names a field of the record by its name, at the record's
  top level (`crates/core/src/expr.rs`).
- A way out is one of `go`, `otherwise`, `completed`, `failed`. Each time
  a record takes one, the sto says `stoelzl.record.moved`.
- An adapter is told every event. The ClickHouse table keeps `data` as
  JSON, and keeps a field it was not told of
  (`adapters/clickhouse/migrations/`).

So a weave may take a model's answer into its record, choose a way out by
it and finish, and the store shows that the record moved and nothing of
what the answer held. The design loop weave therefore keeps a table of
its own in ClickHouse for what its calls cost, with a setup script, two
users and three secrets of its own. Run on one ClickHouse with Stoe's
setup, the two broke each other (`hopecurrent/infra` pull request 5).

The owner, 2026-12-11:

- "learn toward lightweight, simple, less config, less things knowing
  about each other"
- "I thought only the weave knows what data it's writing to the store?
  could we just have one adapter in stoe that's used by the weave, no
  extra db in weave itself?"
- "we can't hardcode what this weave wants into stoe"
- "we are a lightweight kuburnetes, a github actions without yaml (json
  lol), containerless 1st"

A weave with no container runs no program of its author's: every leaf is
a request. So nothing a command would have to do itself (write a file,
post to an address, hold a token) can be the way. What is left is what
the sto already holds: the record.

## Agreed in the session

The owner's words, each on 2026-12-11.

1. **A weave can add to what an event says.** Asked whether events are
   purely Stoe's own account of a record, or whether a weave may add to
   them: "I think it's ok to add to it."

2. **A weave names fields of the record that its events carry.** "and
   yes, propose weave can name fields in the record that the events will
   carry."

3. **A weave can say an event about the record at a point in the weave,
   and the key is `event`.** "i think we should also be able to emit
   events about the record at any time in the weave. that was more the
   'say' from before (but call it 'event', or why not?)"

## Proposed

The writer's shape. Each point is open until the owner says.

4. **One key, `event`, in two places.**

   At the top of a weave, it names the fields every event about a record
   carries:

   ```json
   { "weavecode": 1,
     "start": "open",
     "event": { "fields": ["repo", "issue"] },
     "state": { } }
   ```

   On a way out, it names that move, and may name more fields for it:

   ```json
   { "completed": "answered",
     "event": { "name": "model-answered", "fields": ["model", "usage"] } }
   ```

5. **A point in a weave is a way out.** A weave has two kinds of place, a
   state and a way out. On a state, with `take` beside it, it is not
   plain whether the event is said before the answer is in the record or
   after. On a way out it is said when the way is taken, with the record
   as it is then, so after a `take`; and `completed` and `failed` may say
   different things.

6. **No seventh type.** The sto already says `stoelzl.record.moved` for
   each way taken. A way's `event` makes that one event carry more. A way
   with no `event`, in a weave with none, says what it says today.

7. **In `data`, two keys more.**
   - `record`: an object of the named fields and their values, as the
     record is when the event is said. Left out when it would be empty.
   - `event`: the way's `name`. Only on the `moved` of a way that has
     one.

   ```json
   { "type": "stoelzl.record.moved", "subject": "issue-1",
     "data": { "from": "asking", "to": "answered", "reason": "Completed",
               "event": "model-answered",
               "record": { "repo": "a/b", "issue": 7,
                           "model": "m", "usage": { "in": 4100 } } } }
   ```

8. **A field is named as a condition names it**: by its name at the
   record's top level. Its value is carried whole, whatever JSON it is.
   A named field the record has not is left out, and is not a fault.

9. **Which events carry the weave's fields**: every one about a record
   the sto holds, so `posted`, `moved`, `gone`, `command.started` and
   `command.ended`. `refused` carries none, as no record was held.

10. **The name is the weave's, and is only in `data`.** It is never an
    event's `type`, so no weave can say one of Stoe's six.

11. **Every adapter is told the same event.** What a weave names is in
    the weave, not in an adapter's entry in a threading. A threading says
    where events go.

12. **Nothing of this is ClickHouse's.** The table takes the two keys as
    it is, with no migration. A store with fixed columns would map them
    in its own folder under `adapters/`.

## Not in this decision

- **Nothing in the middle of a command.** An event is said when a way is
  taken, or when a command starts or ends.
- **Nothing of an answer a `query` brought back** and the record never
  took. A weave that wants it kept takes it.
- **No address or token handed to a command** to say events with, and no
  file a command writes them to. Both were weighed and both need a
  program of the weave's author to run.
- **The design loop weave's own table.** Whether it goes is that weave's
  to decide, once its commands put what a call cost in the record. A
  command that asks a model several times would carry a total; one row
  for each call stays in its own file.

## Open, for the owner

- **A limit on what is carried**, in bytes, and what happens past it.
  None is written here.
- **Whether a record's field may be kept out of every event**, whatever a
  weave names: a record may hold what should not be copied to a store.
- **Whether `weavecode` stays 1.** The two keys are new, and a sto built
  before them refuses a weave that has them.
- **Point 9**: whether `command.started` and `command.ended` should carry
  the fields, or only the events of a record.

## Consequences, if decided

- `cue/weavecode.cue`, the weave's reading in `crates/core`, `step` in
  `crates/engine`, the event in `crates/host`, `adapters/examples.jsonl`
  and `specs/sto.md` change. A brief and a plan item say how.
- `hopecurrent/infra` pull request 5 and issue 3 are closed unbuilt if
  the design loop weave drops its table.
