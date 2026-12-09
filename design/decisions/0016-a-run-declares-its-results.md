# 0016 — A run declares its results

Date: 2026-12-08. Decided by the owner. Supersedes part of decisions 0014 and
0015. Superseded by decision 0018.

## Decision

1. **An effect is written with what comes back from it.** A way out that
   runs an effect names the effect and the results its command may give:

   ```rust
   .state("queued")
       .go("checking").run("check", ["checked"])
   .state("checking")
       .when(arrived("checked").and(input("green"))).go("landing").run("land", ["landed", "refused"])
       .when(arrived("checked")).go("rejected")
       .when(failed("check")).go("queued")
       .after(limit).go("queued")
   ```

2. **What we name is in a string; what is loom's is not.** The effect and its
   results are the definition's own words, so they are strings. That a
   command broke (it crashed, printed something unreadable, or ran out of
   time) is the host's to say and nobody's to name, so it is a directive:
   `failed("check")`.
3. **A command says which of its results it is giving.** One with a single
   result need not say.
4. **Building a loom is refused when:**
   - a way out runs an effect and the state it leads to does not listen for
     every result in the list;
   - that state does not handle `failed` for the effect;
   - a condition waits for an arrival that no `run` declares and no entry
     state receives.

   An effect with an empty list of results is not waited for, and none of
   the three applies to it.
5. **There is one way to write it.** `.effects([...])` with a result's name
   made up from the effect's goes.
6. **A result is the input to the record that ran the effect.** Where the
   host document binds the result to an entry state, it is also held as a
   record there and goes its own way (decision 0014). Where nothing binds
   it, it is the input and is not kept: nothing is stored for it. The engine
   has no state of its own to put it in, and knows no state by name.
   (Reworded 2026-12-08 by the owner: "don't keep it".)

7. **The word is "result".** What a command hands back is its result, the
   usual word for it.

## Why

The owner, reading a definition: "for a second I didn't know how we got
here." Nothing on the page joined `check` to `check-failed`; a reader had to
know a naming rule. And a work item had been left waiting for ever earlier
the same day because a failure had no way out. Written together, a reader
sees where every arrival comes from, and a missing way out is caught when
the loom is built.

## Consequences

- A command may have more than one result that is not a failure: a landing
  is `landed` or `refused`, and both are facts.
- A leaf in a host document no longer says `done` and `failed`.
- The three built-in definitions are rewritten.
