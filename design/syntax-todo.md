# Syntax: to do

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

## To settle

Each is a question for the owner, in order. The first was asked on
2026-12-09 and not replied to.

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

Plan items 22.9, 22.13, 22.14 and 22.17 wait on questions 1 to 7. Item 22.18
waits on question 8. When the owner has settled them, the replies are
written as the next decision and those briefs are brought up to date.
