# 0039 — An event carries fields of its record

Date: 2026-12-11. Decided by the owner, in two parts. The owner agreed
to what is under "Agreed in the session" as it was said. Of what is
under "Chosen by the writer", shown as a proposal with its open points
listed, the owner said: "0039 - idc". So those points are the writer's
choice, made on the owner's word, and the owner may change any of them.
Adds to decisions 0025 and 0037, which stand.

## Context

The words here are the glossary's (`design/glossary.md`); what a weave
may hold is `specs/stol.md`, 2.9 and 2.10, and `cue/weavecode.cue`; what
an event holds is decision 0025. This decision changes none of them
except where "Chosen by the writer" says.

What bears on it, read from the tree on 2026-12-11:

- Nothing in an event comes from the record's own fields, or from what a
  command answered (decision 0025: `data` holds what applies of `from`,
  `to`, `reason`, `message`, `command`, `exit`, `stderr`,
  `duration_ms`).
- What a command answers already comes back to the weave, by `take` and
  `query`; a leaf that is a request answers the same way (decision
  0036).
- Each time a record takes a way out, the sto says
  `stoelzl.record.moved`.
- The ClickHouse table keeps `data` as JSON, and keeps a field it was not
  told of (`adapters/clickhouse/migrations/`).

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
   (Superseded by decision 0046 in its key: the statement is `say`, and
   "event" is not a word of the language.)

4. **Every event carries the fields.** Asked whether the events of a
   command should carry them, or only the events of a record: "all events
   carry the field."

5. **The weavecode version is 0.1.** Of whether the version stays as it
   is with the two keys new: "'weavecode version' not 'weavecode' for the
   versioning. might as well call it 0.1". The word for the number is
   "weavecode version". Decision 0025, point 12, wrote it as 1.

## Chosen by the writer

6. **One key, `event`, in two places.**

   At the top of a weave, it names the fields every event about a record
   carries:

   ```json
   { "start": "open",
     "event": { "fields": ["repo", "issue"] },
     "state": { } }
   ```

   On a way out, it names that move, and may name more fields for it:

   ```json
   { "completed": "answered",
     "event": { "name": "model-answered", "fields": ["model", "usage"] } }
   ```

   (Superseded by decision 0046: what is said is defined under `says` at
   the top, a way out names it with `say`, and the fields every event of
   the trace carries are `says.trace`.)

7. **A way's `event` is said when the way is taken**, with the record as
   it is then, so after a `take`; and `completed` and `failed` may say
   different things. The key is not on a state: there, with `take` beside
   it, it is not plain whether the event is said before the answer is in
   the record or after.

8. **No seventh type.** The sto already says `stoelzl.record.moved` for
   each way taken. A way's `event` makes that one event carry more. A way
   with no `event`, in a weave with none, says what it says today.
   (Superseded by decision 0046: a `say` is its own event,
   `stol.record.said`.)

9. **In `data`, two keys more.**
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

   (Superseded by decision 0046 for `event`: the `moved` carries no name,
   and a say's name is `data.say` of its own event.)

10. **A field is named as a condition names it**: by its name at the
   record's top level. Its value is carried whole, whatever JSON it is.
   A named field the record has not is left out, and is not a fault.

11. **`refused` carries them from what was posted**, when that is a JSON
    object, as no record was held. The owner's "all events" is read to
    reach it; this reading is the writer's.

12. **The name is the weave's, and is only in `data`.** It is never an
    event's `type`, so no weave can say one of Stoe's six.

13. **Every adapter is told the same event.** What a weave names is in
    the weave, not in an adapter's entry in a threading. A threading says
    where events go.
    (Superseded by decision 0046: each adapter is told only what it
    `hears`.)

14. **Nothing of this is ClickHouse's.** The table takes the two keys as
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

## What was open, as the writer settled it

15. **What is carried has a limit.** The named fields, written as JSON,
    are at most 16 KiB for one event. Past that, `record` is left out of
    that event and `data` says `"record_cut": true`. The record itself is
    not touched.
16. **No field is barred.** A weave carries only the fields it names, so
    a field that should not be copied to a store is one a weave does not
    name. Nothing more is built for it.
17. **The key keeps its name, and holds the number.** A weave says
    `"weavecode": 0.1`. A sto refuses any other, `1` included, and
    `GET /health` replies it as `version`. It is its own plan item, after
    the events', as every weave changes with it.

## Consequences

- `cue/weavecode.cue`, the weave's reading in `crates/core`, `step` in
  `crates/engine`, the event in `crates/host`, `adapters/examples.jsonl`
  and `specs/stol.md` change. A brief and a plan item say how.
- `hopecurrent/infra` pull request 5 and issue 3 are closed unbuilt if
  the design loop weave drops its table.
