# 0042 — A weave is tested in process

Date: 2026-12-12. Decided by the owner; points 2 to 12 are the writer's
choice within it, and the owner may change any of them. Adds to decision
0026 (the binary says what a weave does) and rests on decision 0035 (the
host is written once, with no input or output and no clock).

## The owner's words

"yes move runner into stoe test"

## Why

The owner builds weaves with stoe and wants to change one fast, with a
cheap agent making the edits. The first weaves built that way
(`hopecurrent/refine`) came with a shell script that started a real stoe
for each test, with every command replaced by a stand-in that ended as the
test said, and compared each record's states. Nothing in that script knew
those weaves, so it belongs here. And since the host is pure, the test
needs no stoe on a port at all.

## Decision

1. **`stoe test <case file or folder>…` tests a weave.** It is a test of a
   weave: not of stoe, and not of a command. No command is run.
2. **A case is one JSON file**: everything that comes to the weave from
   outside, and where each record must go. Its keys: `weave`, `why`,
   `post`, `answers`, `expect`. A key it does not know is refused.
   - `why`: one sentence, what the case shows.
   - `post`: the records posted, in order. Each has an `id`, a string or a
     number: a case names a record by it, and it is not the ID the stoe
     holds the record under.
   - `answers.<command>.<id>`: a list, one answer for each call of that
     command for that record, in order. `<command>` is the command as the
     weave writes it, a list's items with a space between. An answer may
     hold `set`, fields laid over the record, which is then what the
     command prints; `post`, records posted to the same stoe before the
     command ends; `stderr`; and `exit`, 0 when left out.
   - `expect.<id>.trace`: the states the record entered, in order, the
     state it was placed in first. `expect.<id>.record`: fields it must
     hold at the end; an object wanted is held when each of its fields is,
     and anything else when it is equal.
3. **The weave of a case.** `weave` names its file from the case's folder.
   A case that names none, in a folder named `<name>`, has the nearest
   `<name>.stoe.json` or `<name>/<name>.stoe.json` in its folder or a
   folder above it. So `test/cases/refine/01.json` finds
   `refine/refine.stoe.json` at the top, with nothing written.
4. **A folder named is every `.json` file under it** but a weave's
   (`.stoe.json`), by path.
5. **In process.** It drives the host of `stoe-host` over a store in
   memory, as the contract's "host alone" does: no port, no process, no
   clock, no adapter told, nothing written. Each case has a stoe of its
   own.
6. **A command the host says to start is ended at once** as the case's
   next answer for it says. A call with no answer left fails the case,
   said by the command, the call and the record; the command ends as
   failed, so the trace still shows where the record went.
7. **Time passes by itself.** When no command waits and the host asked to
   be woken, the clock is set to that time and the host is woken. A way out
   `after` is tested with no wait, and the trace printed shows where time
   passed, `waiting > +1h > nudging`.
8. **A case that does not settle within 1000 steps fails** and says so: a
   weave may go round by `after` for ever. A step is one command's ending
   or one wake.
9. **What is printed.** One line a case, `ok` or `not ok`, its name and
   its `why`; under it each record's trace, `id: a > b > c`; for a record
   that went elsewhere, the trace wanted beside the one it made. A record
   that is gone says `(gone)` after its trace. Then, for each weave, the
   ways out no case took; then how many passed. `--json` says the same as
   one object.
10. **A way out is told by its state, how it opened and its target**,
    `checking → spent (completed)`. That is what a record's log says of a
    move: the engine does not say which row it took. Two ways out of one
    state to one target that open the same way, apart only in their
    `when`, are therefore one in this report.
11. **It exits** 0 when every case passed, 1 when one did not, and 2 when
    a case or a weave could not be read; the cases that can be read are
    run all the same. A weave with faults is not run: its faults are
    printed as `stoe check` prints them, and that is 1.
12. **Not here.** Running the weave's real commands (`--real`); a
    debugger; models, saved answers and what a call costs, which are the
    weave's repository's.

## Consequences

- Item 32.1 builds it. `STOE-test` is its requirement.
- "case" and "trace" are words now, in the glossary.
- A weave's repository needs no runner of its own, no `jq`, no `curl`
  and no free port: `stoe test <its cases>`.
- A row's place in the table would tell two ways out apart where point 10
  cannot. The engine would have to say it with each move; nothing asks
  for that yet.
