# 0019 — Loomcode: four parts, and a record that stands alone

Date: 2026-12-09. Decided by the owner, and corrected by the owner the same day. Adds to decision 0018. Supersedes
part of decisions 0018 (points 1 and 2, and the first line of "What
stands"), 0014 (points 5, 6 and 7, and the host binding a record type to an
entry state), 0007 (`unless`) and 0003 (what a definition declares).
Superseded in part by decision 0020 (the words of point 1, and two lines of
point 5).

## Decision

1. **The language is called loomcode for now, and it has four parts.**

   | part | what it is | its words |
   |---|---|---|
   | contact | the loom's surface to the outside | `define`, `start` |
   | movement | state transitions | `state`, `go`, `when`, `otherwise`, `after` |
   | commands | what a state runs | `run`, `take`, `query`, `passed`, `failed` |
   | fields | reading a record's fields | a field, a value, a comparison, `all`, `any`, `not` |

   Nothing else is a word of the language.

   Superseded by decision 0020, point 10: `define` and a value go, and
   `move` is added.

   **Loomcode is written as JSON.** The owner: "json is what we'll use".
   A host reads a definition as a JSON document and nothing else, so it is
   the form with the least around it. The calls in Rust that build a
   definition stay, for tests. The owner: "i think we can keep the rust
   calls for tests". They are no part of the engine, and say exactly what
   the JSON says.

   **Loom is a program that reads JSON.** The owner: "rust is fine i just
   don't think it's worth exposing. just say it's a program that reads
   json." And: "the tool is systems glue. not a programmers tool, really.
   if i'm doing rust programming and need this it's gonna be so i/o heavy
   i might as well go out of the process." What loom offers outside itself
   is three things: the JSON definition, HTTP for records, and commands
   that are handed a record and exit with a status. The Rust beneath is
   internal. It is not offered as a library, and nothing outside this
   repository is promised any of it. Both hosts are in this repository,
   and are inside that line.

2. **A record stands alone.** A record moves only by its own table and its
   own commands. An arriving record does not name a held record and is not
   its input. `arrived(...)`, a condition that reads another record's
   fields, and finding a held record by `dependsOn` all go.

3. **The engine assumes one thing about a record: its `state`.** It reads
   nothing else of the record unless a condition in the definition names a
   field. It reads nothing from an envelope. The ID a record is held under
   is the store's to hand out, and the engine never looks inside it.
   Dropping a record that arrives twice is the store's or the host's.

4. **A command is known by a number.** The owner: "the host says 'run this
   command' and it gets back 'doing it! command #50424820 running.' then
   later, 'command 50424820 done! result: etc etc'". An ending is reported
   by that number. The loom hands the number out and reads it back, silently:
   a definition never mentions it and a host only passes it on. Which record
   the command was for is not the host's to know. This replaces naming a
   stay by a record's ID and the time it entered its state.

5. **Contact.**
   - `define(name)` names the loom. Superseded by decision 0020, point 9:
     `define` is dropped.
   - `start` marks the state an arriving record is placed in.
   - A side channel is declared from outside the definition, where the loom
     is invoked or described. The owner: it "associates record source from
     outside with a state inside. just names a state". The definition has
     no word for it.
     Superseded by decision 0020, point 8: nothing is declared, and a
     sender may name any state.
   - There are no record types. `consumes` is removed for now, and `gate`
     is dropped.
   - `produces` is gone, with `carrying`, `set` and `entered_at_plus`.
     Nothing in the language says a record leaves. A
     record reaches a receiver because a state's command sent it. The
     owner: "receiver should know state because it wasn't sent the record
     if it didn't go through a certain state."
   - A loom has one way out for records, not one for each type.

6. **Movement.**
   - `when(condition)`: the way out happens when the condition is true.
   - `otherwise()`: kept, beside `when`.
   - `after(duration)`: kept.
   - `unless` is set aside as not needed yet.

7. **Commands** are as decision 0018 says: `run`, `take` and `query`, at
   most one for each state, and `passed()` and `failed()` after them. A
   command is handed the record on standard input.

8. **Fields.**
   - A condition may read the record's fields.
   - A condition may read what `query` brought back. That is its only use:
     a condition for movement, and nothing else.
   - `take` is the only thing that writes a record.
   - `subset` and `prefixed` are set aside as not needed yet. So are `now`
     and `since_entered` as things a condition reads; `after` covers time.

9. **`dev`, `ci` and `runner` are examples.** No host knows a definition
   by name. The owner: "dev and ci aren't built in. they belong outside
   the engine. the runner loom? pretty sure that leaked in too."

## Why

The owner, on what the engine may assume: "the engine doesn't know anything
about a record's fields. right? what assumptions is it making about
'identity'. we made that up with sublooms. now, not needing it".

Nearly everything the engine knew about IDs was built so that a command's
result could reach the one record that ran it. Decision 0018 removed
results. What was left was one sentence under "What stands": a posted record
may name a held record and be its input. Six conditions in the tree used it,
four in `dev` and two in `examples/intake`, and each is a record waiting for
something a command of its own can wait for instead. With that sentence gone
the engine needs nothing from an envelope.

On size, the owner: "the engine is way too big. should be 500ish for engine,
core quite a bit more. core is additive". On 2026-12-09 `step`, records, the
store, the lookup and the types were about 950 lines of code without
comments. The language, the build checks, serving and the host document were
about 2,500 more, in the same two crates.

On producing, the owner: "carrying? why is this here. generally i didn't get
producing records. not sure i want that." As built, a loom that produced
made a new record of a declared type and copied chosen fields into it, and
the record that came in never left. That is not a record in and a record
out.

## What this removes

- `arrived(...)`, and a condition reading the input's fields.
- A held record's note of the record it names, and carrying it on.
- `Store::named`, and stepping a held record because another arrived.
- Who sent a record, as something `step` is told.
- Record types: `consumes`, the envelope's `type` as the engine reads it,
  and a host binding a type to an entry state.
- `produces`, `carrying`, `set`, `entered_at_plus`.
- With nothing produced, what the hosts did with produced records: serving
  them, polling an upstream for them, and notifying a downstream.
- `gate`, `unless`, `subset`, `prefixed`, `now`, `since_entered`.
- The built-in definitions (done: pull request 105).

## What stands

- Decision 0018, apart from what is named above.
- Where a command is found (decision 0017, points 1, 2 and 4).
- The ways out of a state are tried in the order written, and the first
  open one is taken (decision 0008).
- A state's own timeout (decision 0011), written `after`.

## Not decided here

- The syntax: how each word is written in JSON, and how a condition is
  written to read what `query` brought back.
  The owner: "we've talked about semantics. syntax is probably worth a
  chat."
- How a side channel is declared from outside, and how a sender names it.
- How the engine and the parts around it are split, so the engine is near
  500 lines.

## Consequences

- The engine and the hosts are as decisions 0014, 0016 and 0018 made them
  until this is built. Plan section 22 is redone against this decision.
- The examples `dev`, `ci`, `runner` and `intake` cannot be written as they
  are in loomcode. Each is rewritten with commands, or goes.
