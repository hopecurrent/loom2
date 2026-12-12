# 0020 — How loomcode is written

Date: 2026-12-09. Decided by the owner, in conversation, one question at a
time. Adds to decisions 0018 and 0019. Supersedes part of decision 0019:
the words of point 1 (`define` and a value go, `move` is added) and two
lines of point 5 (`define(name)`, and a side channel being declared from
outside). Superseded in part by decision 0021: `passed`, `failed` and
`otherwise` hold the state, in place of `true` and `go`.

Decision 0019 settled what loomcode means and left how it is written. The
questions were plan item 22.1's Q1 and Q2, asked as the eight questions of
`design/syntax-todo.md`. The numbers below are that file's.

## Decision

1. **A state is one object with named parts** (question 1). The owner:
   "let's do object for now."

2. **`start` is at the top of the definition and names the state**
   (question 2). The states are under `state`, each under its name. A
   second start cannot be written.

   ```json
   {
     "start": "received",
     "state": { "received": { … }, "building": { … } }
   }
   ```

3. **A state's ways out are one list under `move`** (question 3). The
   owner: "I think I want number 2, but replace the \"go\" key with
   \"move\"". Each way out is a small object: what opens it, and `go`, the
   state it goes to. They are tried in the order written and the first open
   one is taken (decision 0008). `move` is a new word of the language.

   ```json
   "triage": {
     "move": [
       { "when": …, "go": "building" },
       { "when": …, "go": "refused" },
       { "otherwise": true, "go": "parked" },
       { "after": "30m", "go": "stale" }
     ]
   }
   ```

4. **A state's command is a key of the state, and `passed` and `failed`
   are entries in `move`** (question 4). The owner: "1, in move". A
   condition sits beside `passed` or `failed` as `when`.

   ```json
   "received": {
     "run": "./validate",
     "move": [
       { "passed": true, "when": …, "go": "building" },
       { "passed": true, "go": "queued" },
       { "failed": true, "go": "refused" },
       { "after": "30m", "go": "stale" }
     ]
   }
   ```

5. **A comparison takes a field's name, then a value** (question 5). The
   owner: "1, name then value". The left is always a field of the record
   and the right is always a value. A field on the right is written
   `{ "field": "limit" }`. A value is written as itself, so `value` is not
   a word. The comparisons are `eq`, `ne`, `lt`, `le`, `gt` and `ge`.
   `all` and `any` hold a list of conditions, and `not` holds one.

   ```json
   "when": { "all": [
     { "ge": ["size", 3] },
     { "not": { "eq": ["kind", "draft"] } }
   ] }
   ```

6. **What `query` brought back is read with `{ "query": "open" }` in place
   of the field's name** (question 6). The owner: "1, mark with query". No
   word is added. A bare name is always a field of the record, so one
   condition can read both.

   ```json
   "checking": {
     "query": "./count-open",
     "move": [
       { "passed": true, "when": { "eq": [{ "query": "open" }, 0] }, "go": "done" },
       { "passed": true, "go": "waiting" },
       { "failed": true, "go": "refused" }
     ]
   }
   ```

7. **A command is written as a string or as a list** (question 7). The
   owner: "allow both for commands. choice 3". A string is the line to
   run. A list is the program and each argument.

   ```json
   "run": "./validate --strict"
   "run": ["./validate", "--strict"]
   ```

8. **No side channel is declared: a sender may name any state** (question
   8). The owner: "honestly i can see all these being useful, but the
   loosest seems the best at the moment." `POST /records` places a record
   at the start. `POST /records?state=ruling` places it in that state. A
   state the definition does not have is refused. The host document lists
   no channels. The other two choices, the host document listing the
   states that are open, or giving each channel a name of its own, may
   come back.

9. **`define` is dropped.** The owner, of `"define": "intake"`: "is that
   doing anything for us", then "1, drop it". Nothing in the language
   refers to the loom's name and the engine never reads it. The name comes
   from where the loom is started: `--name`, or else the definition's file
   name.

10. **The words of the language, after this decision.**

    | part | its words |
    |---|---|
    | contact | `start` |
    | movement | `state`, `move`, `go`, `when`, `otherwise`, `after` |
    | commands | `run`, `take`, `query`, `passed`, `failed` |
    | fields | `field`, `eq`, `ne`, `lt`, `le`, `gt`, `ge`, `all`, `any`, `not` |

    Nothing else is a word of the language.

## A whole definition

```json
{
  "start": "received",
  "state": {
    "received": {
      "run": "./validate --strict",
      "move": [
        { "passed": true, "when": { "ge": ["size", 3] }, "go": "checking" },
        { "passed": true, "go": "building" },
        { "failed": true, "go": "refused" },
        { "after": "30m", "go": "stale" }
      ]
    },
    "checking": {
      "query": ["./count-open", "--mine"],
      "move": [
        { "passed": true, "when": { "eq": [{ "query": "open" }, 0] }, "go": "building" },
        { "passed": true, "go": "ruling" }
      ]
    },
    "ruling": {
      "move": [
        { "when": { "all": [
            { "eq": ["ruling", "yes"] },
            { "not": { "eq": ["kind", "draft"] } }
          ] }, "go": "building" },
        { "otherwise": true, "go": "refused" }
      ]
    },
    "building": { "take": "./build" },
    "refused": {},
    "stale": {}
  }
}
```

## Read without asking

Each follows from a choice above with one sensible reading. The owner may
object to any line; an objection is a new decision.

- `passed`, `failed` and `otherwise` are written `true`, and `after` holds
  a length of time, as a way out is written today. Superseded by decision
  0021: each holds the state it goes to, and the examples above are
  written `{ "passed": "queued" }`.
- A state with no command and no way out is written `{}`.
- A list's first item is looked up as a name is (decision 0017), and a
  list is never handed to `sh -c`, so nothing in it is split or quoted.
- `{ "query": … }` and `{ "field": … }` may each stand on either side of a
  comparison.
- A record sent to a state the definition does not have is refused as a
  record the gate does not pass is, and nothing is held.
- The Rust calls tests use mirror this form, as decision 0019 says.

## What this removes

- `define`, and a definition's name as something the definition says.
- `value` as a written word.
- A side channel as something declared: the host document's list of them,
  a flag for each, and the engine being handed them.
- `"loom"`, `"entries"` and `"states"` as keys of the document, and a state
  written as a list.

## What stands

- Decision 0019, apart from what is named above.
- Decision 0018: one start, three verbs, at most one command for each
  state.
- The ways out of a state are tried in the order written (decision 0008).
- Where a command is found (decision 0017, points 1, 2 and 4), until the
  owner says otherwise: see below.

## Not decided here

- **Where a command comes from.** The owner, of decision 0017's order (the
  host document's `leaves`, then the `leaves` folder, then `sh -c`):
  "seriously questioning this, but ok." It stands until the owner takes it
  up.
- **How a condition reads a field that holds true or false by itself.**
  Not asked. `{ "eq": ["green", true] }` says it with what is decided.
- **How the engine and the parts around it are split** (plan item 22.1,
  Q3).

## Consequences

- Plan section 22: 22.9, 22.13, 22.14, 22.17 and 22.18 no longer wait on
  the owner. 22.18 is smaller: a sender names a state, and nothing is
  declared. A new item, 22.40, gives the JSON form its new shape before
  22.14 writes the verbs into it.
- `specs/stol.md`: `LOOM-words` lists the words above, and
  `LOOM-side-channel` says a sender may name any state.
