# 0025 — Before the first deploy

Date: 2026-12-10. Decided by the owner, asked one after another. Settles
what decisions 0022, 0023 and 0024 left "not decided", as far as a first
deploy needs.

The owner: "please stop leaving things open. just ask immediately."

## A standing rule

**Where the field has a standard, Stoe uses it, and the owner is not
asked.** The owner, of the health reply: "whatever is industry standard.
use this answer where possible".

## Decision

1. **Six events.** `posted`, `refused`, `moved`, `gone`, and a command
   `started` and `ended`. (The owner: "Five, plus RecordGone".)

2. **An adapter is a command or an address.** A threading lists adapters.
   Each is a program handed the event on its stdin, or an address the
   event is posted to, and may name the kinds of event it takes. A Worker
   takes only addresses.
   (Superseded in part by decision 0046: an adapter names what it hears,
   under `hears`, which it must write; the six are heard as `trace`, or each
   by its type.)

3. **The first adapter writes to ClickHouse Cloud.**

4. **The record's log is in the first deploy** (decision 0024).

5. **How much of one command's stderr is kept is set in the threading:
   8 KB when it says nothing.** The owner: "from json config files, 8kb if
   unspecified make up a name for it". The name is `log_keep`. What is
   kept is the end, and an entry that was cut says so.

6. **Every move is in the log**, with or without a command.

7. **A record with its log is served at its own path**,
   `GET /records/{id}`. `GET /held` lists records without their logs.
   (Superseded in the path by decision 0044: the list is `GET /records`,
   and `/held` is removed.)

8. **Stoe's facts of a record are its ID, its state, since when, and its
   log.** They sit beside the record:
   `{"id", "state", "since", "log", "record": {…}}`. `state` leaves the
   record: a command cannot move a record by rewriting it.

9. **One shared token guards every request.** `/health` is open.

10. **The first draft deployed holds issues**: one is posted, waits to be
    taken, and is completed or failed. No container, no model key.

11. **That draft lives in `examples/`, and a button in this repository
    deploys it.** The owner allows one file under `.github/` for it.

12. **A draft says `"weavecode": 1`, and one that does not is refused.**

13. **The binary is `sto`.** The Rust crates are `stoe-*`. The repository
    is `stoelzl`; the owner renames it on GitHub.

## Read without asking, by the standing rule

- **An event is a CloudEvent**, version 1.0, as JSON: `specversion`, `id`,
  `source` (the draft's name), `type`, `time`, `subject` (the record's
  ID), `data`. The types are `stoelzl.record.posted`,
  `stoelzl.record.refused`, `stoelzl.record.moved`, `stoelzl.record.gone`,
  `stoelzl.command.started`, `stoelzl.command.ended`. `data` holds what
  applies of `from`, `to`, `reason`, `message`, `command`, `exit`,
  `stderr`, `duration_ms`.
- **A reason is one of**: `Posted`, `Refused`, `Completed`, `Failed`,
  `TimedOut`, `When`, `Otherwise`, `After`, `Gone`.
- **The token is sent as `Authorization: Bearer <token>`.** A request
  without it is answered 401 with `WWW-Authenticate: Bearer`.
- **The health reply is at `GET /health`**, as `application/health+json`:
  `status` (`pass`), `releaseId` (the build of Stoe), `version` (the
  weavecode version), and the draft's name and the SHA-256 of its file.
- **A secret is never written in a threading.** Where a threading needs
  one (the token, an adapter's headers) it names an environment variable:
  `{ "env": "NAME" }`.
- **The deploy runs when its button is pressed**, and not on a merge. The
  owner's answer to when was "it depends on the weave"; this is the
  narrowest reading.

## In a threading

```json
{
  "loom": "examples/issues/issues.json",
  "port": 3000,
  "data": "issues.journal",
  "token": { "env": "STOE_TOKEN" },
  "log_keep": "8kb",
  "adapters": [
    { "command": "adapters/append-to-file" },
    { "url": "https://example.clickhouse.cloud:8443/?query=…",
      "headers": { "X-ClickHouse-Key": { "env": "CLICKHOUSE_KEY" } },
      "events": ["stoelzl.record.moved", "stoelzl.command.ended"] }
  ]
}
```

The key `loom` names the draft until the sweep of names.

## Not before the first deploy

`retry`, a comment in a draft, `loom check`, written limits, watching,
labels, and the split of the engine (22.35).
