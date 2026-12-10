# Syntax: to do

**Done, 2026-12-09: every question here is decided, in decision 0020
(`design/decisions/0020-how-loomcode-is-written.md`). This file is kept as
the record of the chat. The decision is what counts. Decision 0021 then
changed one thing: `passed`, `failed` and `otherwise` hold the state, in
place of `true` and `go`.**

Date: 2026-12-09. Decision 0019 settled what loomcode means. How it is
written is not settled. The owner: "we've talked about semantics. syntax is
probably worth a chat." This file is the list for that chat. It is plan item
22.1, question Q1, with Q2 beside it.

## Settled, so not asked again

- Loomcode is written as JSON. A host reads a definition as a JSON document
  and nothing else.
- The Rust calls stay for tests only, and say exactly what the JSON says.
- `start` is written `start`.
- `when(condition)`: the way out happens when the condition is true.
- The words, and no others: `define`, `start`, `state`, `go`, `when`,
  `otherwise`, `after`, `run`, `take`, `query`, `passed`, `failed`, a field,
  a value, a comparison, `all`, `any`, `not`.
- A side channel has no word in a definition. It is declared from outside.
- A command's number has no word. The loom hands it out and reads it back.

## Replies, 2026-12-09

The owner's replies in the syntax chat, in order. Written as the next
decision when the list is done.

- **Question 1: a state is one object with named parts.** The owner:
  "let's do object for now."
- **Question 2: `define` and `start` are both at the top, and `start` names
  the state.** The states are under `state`.

  ```json
  { "define": "intake",
    "start": "received",
    "state": { "received": { … }, "building": { … } } }
  ```
- **Question 3: a state's ways out are one list under `move`, each way out
  a small object.** The owner: "I think I want number 2, but replace the
  \"go\" key with \"move\"". `move` is a new word: decision 0019 lists
  fifteen and says nothing else is a word, so the next decision adds it.
  `go` keeps one meaning, the state a way out goes to.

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
- **Question 4: `passed` and `failed` are entries in `move`, like every
  other way out.** The owner: "1, in move". The command is a key of the
  state. A condition sits beside `passed` or `failed` as `when`.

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
- **Question 5: a comparison takes a field's name, then a value.** The
  owner: "1, name then value". The left is always a field and the right is
  always a value; a field on the right is written `{ "field": "limit" }`.
  `value` is not written. The six comparisons stay: `eq`, `ne`, `lt`, `le`,
  `gt`, `ge`. `all` and `any` hold a list, `not` holds one condition.

  ```json
  "when": { "all": [
    { "ge": ["size", 3] },
    { "not": { "eq": ["kind", "draft"] } }
  ] }
  ```
- **Question 6: what `query` brought back is read with
  `{ "query": "open" }` in place of the field's name.** The owner: "1, mark
  with query". No word is added. A bare name is always the record's field,
  so one condition can read both.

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
- **Question 7: a command is written as a string or as a list.** The
  owner: "allow both for commands. choice 3". A string is the line to run.
  A list is the program and each argument.

  ```json
  "run": "./validate --strict"
  "run": ["./validate", "--strict"]
  ```

  Read without asking, for the owner to correct: a list's first item is
  looked up as a name is (decision 0017), and a list is never handed to
  `sh -c`, so nothing in it is split or quoted.

  Noted, not decided: the owner is "seriously questioning" where a command
  comes from as decision 0017 has it (the host document's `leaves`, then
  the `leaves` folder, then `sh -c`). It stands until the owner says
  otherwise.
- **Question 8: nothing is declared; a sender may name any state.** The
  owner: "honestly i can see all these being useful, but the loosest seems
  the best at the moment." `POST /records` places a record at the start.
  `POST /records?state=ruling` places it in that state. A state the
  definition does not have is refused. The host document gets no
  `channels`. Listing the open states, or naming a channel apart from its
  state, may come back later: the owner sees a use for each.

- **After the eight: `define` is dropped.** The owner, of
  `"define": "intake"`: "is that doing anything for us", then "1, drop it".
  Nothing in the language refers to the loom's name and the engine never
  reads it. The name comes from where the loom is started: `--name`, or
  else the definition's file name. This overrides question 2's reply as far
  as `define` goes, and takes a word from decision 0019's fifteen. Contact
  is one word, `start`.

  ```json
  { "start": "received",
    "state": { "received": { … }, "building": { … } } }
  ```

All eight are replied to. The replies are decision 0020, and the briefs
that waited (22.9, 22.13, 22.14, 22.17, 22.18) are brought up to date.

## The questions, as they were asked

Each was a question for the owner, in order. The replies are above.

1. **Is a state an ordered list of small objects, or one object with named
   parts?**

   An ordered list, as the plan sketches:

   ```json
   "received": [
     { "start": true },
     { "run": "./validate" },
     { "passed": true, "go": "building" },
     { "failed": true, "go": "refused" }
   ]
   ```

   One object:

   ```json
   "received": {
     "start": true,
     "run": "./validate",
     "passed": "building",
     "failed": "refused"
   }
   ```

   The list keeps the order of ways out, which decides which is taken when
   two are open (decision 0008). The object is shorter, and cannot hold two
   `when` ways out without a list inside it.

2. **How is the loom named and the start marked?** Today the name is under
   `"loom"` and entry states are a list under `"entries"`. Decision 0019's
   words are `define` and `start`.

3. **How is each way out written?** `passed`, `failed`, `when`, `otherwise`
   and `after`, each with `go`. Today: `{ "when": …, "go": … }`,
   `{ "otherwise": true, "go": … }`, `{ "after": "30m", "go": … }`.

4. **How is a way out written that is `passed` or `failed` and also has a
   condition?** The plan reads this as allowed, the passed ways out a ladder
   among themselves.

5. **How is a condition written?** Today: `{ "field": "size" }`,
   `{ "value": 3 }`, `{ "ge": [a, b] }`, `{ "all": [ … ] }`. The words kept
   are a field, a value, a comparison, `all`, `any`, `not`.

6. **How does a condition read what `query` brought back?** The plan's
   suggestion adds no word: in a state that ran `query`, a field reads what
   came back. The other reading is a word of its own, so a reader can tell a
   record's field from what the command printed.

7. **How is a command written?** As the line to run, `{ "run": "./check" }`,
   looked up in the host document's `leaves`, then the `leaves` folder
   beside the definition, then run with `sh -c` (decision 0017).

8. **How is a side channel declared from outside, and how does a sender
   name it?** (Plan Q2.) The plan's suggestion: the host document lists the
   states, `"channels": ["ruling"]`; a sender posts to
   `POST /channels/{state}`; `POST /records` goes to the start; a name not
   listed is refused.

## Waiting on this

Nothing. Plan items 22.9, 22.13, 22.14, 22.17 and 22.18 waited on these
questions, and no longer do.
