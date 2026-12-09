# 0018 — Three roles, three verbs

Date: 2026-12-09. Decided by the owner. Supersedes decision 0016. Supersedes
part of decisions 0014 (points 3 and 4, for `take` only), 0015 (what a leaf
hands back) and 0017 (point 3).

## Decision

1. **A loom is a record in, and a record out one of two ways.** A record
   comes in. It goes out finished, or it comes back rejected. There is
   nothing else at the edge of a loom.
2. **Three roles: start, finish, rejected.** Those are the words, and for
   now the only ones. The engine acts on the role and knows no other state
   by name. Only the start is required. A record that reaches the finish
   goes out as it is. A record that reaches rejected goes out as a record of
   type `rejected`, holding the record and what the command printed.
   (Reworded 2026-12-09 by the owner: one word each, and "there's just one
   required state".)
3. **A command is a leaf, and the loom contains it.** A command is inside
   the loom and is no part of its edge. What a command hands back is never a
   record: it is not stored, not held in a state, and not served. A command
   only affects the journey of the record that ran it.
4. **Three verbs.** They differ in one thing, what loom does with what comes
   back:

   | verb | the record afterwards | what the ways out may test |
   |---|---|---|
   | `run` | untouched | the exit status |
   | `take` | replaced by what the command printed | the exit status, and the new record |
   | `query` | untouched | the exit status, and the JSON that came back |

   The verb tells a reader whether the record can change.
5. **A state has at most one command.** Two commands are two states.
6. **`take` replaces the record on exit status 0 only.** On any other status
   the record is as it was. Loom does the replacing; the command only prints.
7. **What `query` brings back lasts for one decision.** The ways out of that
   state may test it, and then it is gone.
8. **A crash or a timeout is a non-zero exit like any other.** The engine has
   no separate idea of a broken command.
9. **The ways out after a command are `.passed` and `.failed`.** Exit status
   0 is passed; any other is failed. No condition is written for them:

   ```rust
   .state("checking").run("./check")
       .passed().go("landing")
       .failed().go("queued")
   ```

10. **A way out that is not written is nowhere to go, and the record is
    gone.** A state with a command may write `.passed`, `.failed`, both or
    neither. When the command ends the way that was not written, the record
    is not held and nothing goes out for it. Nothing is assumed in its
    place. The owner, 2026-12-09: "probably fine to let it disappear. maybe
    even healthy. let's allow disappearing." Writing `.failed` to a rejected
    state is strongly recommended.
11. **A command run only for its effect needs nothing new.** It is a state
    with a `run` whose `.passed` and `.failed` go to the same state, or
    with neither where the record is wanted no further.

## Why

The owner: "I'm really about reducing the complexity here. I want a smaller
engine. bite sized. zero, zero, zero room for implementation detail." And on
commands: "it's inside the loom, encapsulated by it. don't try and fit the
outside world into the loom interface. contain it instead."

Decision 0016 made a command's return into a thing of its own: a named
result, sometimes a record and sometimes not, bound or not bound to an entry
state, with a failure type the host alone could make and a path of its own
into the loom. All of it existed to carry a reply back to the one record
waiting for it. A command that is contained needs none of it. Its exit
status is what every tool already gives, so a loom fits what is already
there: "that would integrate well with devops stuff. that's what this is
mostly about".

On `query`, the owner: it "means you know you don't want to change the
record. that's important to know reading it."

## What this removes

- The list of results on a run, and the build refusals about them.
- `failed("effect")` and the `<effect>-failed` record type.
- A result as a record, kept or not kept, bound or unbound.
- The path that carries results into a loom apart from posted records.
- More than one command started by one move.

## What stands

- A record posted from outside is still a record, may still name one held
  record, and is still that record's input for one step (decision 0014).
- Where a command is found: the host document, the definition, or the
  `leaves` folder (decision 0017, points 1, 2 and 4).
- A state's own timeout (decision 0011).
- A command's exit counts only for the stay that started it. This has no
  syntax.

## Not decided here

- How a state is marked as the start, the finish or rejected.
- Joining several commands in one state with and/or. The owner: "maybe
  extend with and/ors of external stuff, idc at the moment."

## Consequences

- The engine and the three built-in definitions are as decision 0016 made
  them until this is built.
- `take` is the one place a record is the same record but changed.
