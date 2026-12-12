# 0044 — A stol serves its records as REST

Date: 2026-12-12. Decided by the owner. Points 6 to 14 are the writer's
choice within it, and the owner may change any of them. Supersedes, in
decision 0025, the path `GET /held` (points 7 and 8 say what it serves;
that stays, at `GET /records`). Adds to 0025 (the reasons, the event
`gone`) and rests on 0035 (the host is written once, and every place
carries it).

## The owner's words

"can we make it rest? what's basic CRUD? change about everything."

Of `GET /held`: "I thought 'GET /held' returned things in the 'held'
state".

Of a delete while the record's command runs, the same day: "i think
delete still makes sense at that time. patch - agree it's a bad time to
patch it."

## Why

A stol served a record at three places that did not read as one thing:
`POST /records`, `GET /records/{id}`, and `GET /held`, whose name read as
a state. And there was no way to change a record from outside but to
post another, so a record waiting in a state with no command, for a
person's answer, could be moved only by a timeout. One noun, `records`,
and the methods HTTP already has for it, say all of it. Nothing is
deployed, so what is served today may break.

## Decision

1. **One noun, `records`.**

   | request | what it does |
   |---|---|
   | `POST /records` | as before: the body is the record, `?state=`, `Idempotency-Key` |
   | `GET /records` | every record held, each `{"id","state","since","record"}`, as `GET /held` gave it |
   | `GET /records?state=<state>` | only the records in that state |
   | `GET /records/{id}` | as before: one record, with its log |
   | `PATCH /records/{id}` | changes fields of the record, never its state |
   | `DELETE /records/{id}` | the record is no longer held |
   | `GET /weave` | the weave this stol runs |
   | `GET /health`, the manifest | as before |

2. **`/held` is removed.** It is answered as any path a stol does not
   serve: 404.
3. **A patch never sets the state.** A record reaches a state only by a
   way out the weave writes. A patch keeps that: it changes what the
   conditions read, and the weave moves the record. After a patch the
   stol tries the ways out of the record's state again, with the record
   as it now is, so a record waiting in a state with no command moves
   when a `when` now opens.
4. **A delete is not refused while the record's command runs**; a patch
   is, with 409: the command was handed the record as it was.
5. **`PUT` is not served.** A method a path does not take is 405 with
   `Allow`, as before.
6. **The filter.** `?state=` is read as a post's is. A state the weave
   does not have is refused as a post sent to one is, 422 in the same
   words. Nothing arrived, so no event `refused` is said. A state the
   weave has and no record is in gives an empty list.
7. **A patch is a JSON Merge Patch** (RFC 7396): a field given is set, a
   field given as `null` is removed, an object given is laid over the
   object there. Its body is a JSON object, sent as JSON of any kind
   (`application/json`, `application/merge-patch+json`), and no longer
   than a post may be. `state` in a patch is a field of the record, as it
   is in a post (decision 0025, point 8).
8. **What a patch is refused for.** A record not held: 404, as a `GET` of
   it. A body that is not a JSON object: 400. A body that is not said to
   be JSON, is too long or does not parse: 415, 413, 400, as a post. A
   record whose state's command is running: 409. Nothing is changed by a
   patch refused.
9. **The reply to a patch** is the record as `GET /records/{id}` gives it
   after the step: 200.
10. **The patch and any move are in the record's log.** The patch is one
    entry, with the reason `Patched`, no `from`, and `to` the state the
    record was in; a move after it is the next entry, as any move. The
    time the record entered its state does not change, so a timeout of
    the state opens when it would have.
11. **No event says a patch.** The six events stay six. A move a patch
    opens is said `moved`, and a command it starts `started`, as any.
12. **A delete is said `gone`**, the event a record let go is said with,
    and its reason is `Deleted` where a record let go says `Gone`. The
    reply is 204 with no body; a record not held is 404, as a `GET` of
    it. The post's `Idempotency-Key` still names the ID the record was
    held under, as for a record let go.
13. **A delete while the command runs.** The record is gone at once. The
    host says which command to stop; a place that can end a running
    command ends it, and a place that cannot lets it run to its end. Its
    ending, when one is said, is shown to no record: it moves nothing, is
    no failure, and is not said `ended`.
14. **`GET /weave`** is the bytes the stol was handed, sent as they are,
    as `application/json`, behind the token like the rest. A host handed
    a stol's parts and no bytes answers 404.

## Not in this decision

- An event for a patch.
- Ending a running command on a Worker when its record is deleted: the
  container runs to its end and its ending is dropped.
- A patch while the record's command runs, by any rule (queue it, lay it
  over what the command prints): it is refused.
- Listing by anything but the state; pages of a long list.
- `PUT`, and a patch in any other form (JSON Patch, RFC 6902).
- Changing a record's state from outside. That is a post to
  `?state=`, of a new record.

## Consequences

- Item 33.1 builds it. `STOL-http-held` is the list and its filter;
  `STOL-patch`, `STOL-delete` and `STOL-http-weave` are new.
- The reasons are eleven: `Patched` and `Deleted` are added.
- Everything that asked `/held` asks `/records`: `stol dash`, the
  scripts, the guides and the examples.
- The contract every place passes has cases for the list, the filter, a
  patch that opens a way out, a patch refused while a command runs, a
  delete, a delete while a command runs, and `/held` gone.
