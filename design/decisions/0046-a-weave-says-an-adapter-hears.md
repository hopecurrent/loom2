# 0046 — A weave says; an adapter hears

Date: 2026-12-12. Decided by the owner, in a design conversation that
day, read as a programming language. What is under "The owner's words" was
said or accepted by the owner as written. What is under "Chosen by the
writer" the owner did not settle, and may change. Supersedes, in decision
0039, points 3, 6, 8, 9 and 13, and the key `event` wherever 0039 writes
it; supersedes, in decision 0025, point 2 where it says an adapter is told
every event or the types it names. The rest of both stands: what is said
goes out as a CloudEvent (0025), and the fields a weave names are carried
whole, cut past 16 KiB (0039, points 10, 11, 15 and 16).

## Context

The words here are the glossary's (`design/glossary.md`), as they were on
`main` at `6bee60b`. What bears on it, read from the tree that day:

- A weave may say `"event": { "fields": [...] }` at its top, the fields
  every one of the six events about a record carries, and
  `"event": { "name": ..., "fields": [...] }` on a way out, which adds a
  name and more fields to the `moved` of that move (decision 0039).
- A threading lists `adapters`. Each is told every one of the six, or
  only the types its `events` names (decision 0025, point 2).
- What a state runs is called a **leaf** in the glossary, the spec and the
  code (`leaves` in a threading, the folder `leaves/` beside a weave,
  `leaf.rs` in the Worker), though the weave itself writes only `run`,
  `take` and `query`.

Seen as a language, a weave already had two kinds of thing, and the key
`event` was a third written as if it were data.

## The owner's words

All on 2026-12-12.

1. **A weave has three kinds of thing.** Calls: `run`, `take` and
   `query`, three forms of one thing, a call. Control flow: `go`, `when`,
   `after`, `completed`, `failed` and `otherwise`. And one statement:
   `say`. The owner: "i think from a language perspective clearly
   statement is needed", "say as the verb for 'make a statement' is
   fine", and "go, when, after is all control flow".

2. **"Call" is the word for what a state runs, in place of "leaf".** The
   owner: "leaf is fine to rename to call. but we didn't really have
   'leaf' in there. it was different forms of call."

3. **"Event" leaves the language.** The owner: "event doesn't belong in
   the language then." The key `event` on a way out becomes `say`. What a
   stol sends out is still a CloudEvent on the wire (decision 0025): that
   is the adapter's concern, not weavecode's, and **event** stays the word
   for it there and nowhere else.

4. **`say` is a side effect and a notice, not the work.** It is said when
   its way out is taken. Nothing in the weave reads it or waits for it,
   and no way out is chosen by it. The owner: "i was thinking say would
   be a statement used along the way, kind of like a side effect", and
   "say is notify, basically. then you gotta GET for the meat." Whoever
   hears it fetches the record from the stol, at `GET /records/{id}` or
   `GET /records?state=` (decision 0044). So the limit on what is carried
   stays (0039, point 15), and no way to carry a whole record is added.

5. **What a weave can say is defined once, at the top, and a way out
   names it.** The block at the top defines, and says nothing by itself.
   The owner accepted this form ("i get says in the weave"):

   ```json
   {
     "weavecode": 0.1,
     "says": { "answered": ["model", "usage"], "refused": ["reason"] },
     "start": "asking",
     "state": {
       "asking": {
         "take": "ask",
         "move": [
           { "completed": "done",   "say": "answered" },
           { "failed":    "broken", "say": "refused" }
         ]
       },
       "done": {}, "broken": {}
     }
   }
   ```

   A `say` that names nothing the block defines is a fault, said at its
   way out, as a way out to a state the weave does not have is.

6. **An adapter says what it hears, and one that hears nothing is a
   fault.** In a threading each adapter has `"hears": [...]`, as in
   `"hears": ["trace", "answered"]`. Of an adapter with no list being told
   everything, the owner: "eeh..... how about it's told nothing", then
   "'hears' works", over `takes` (which reads as the call `take`) and
   `listens`. The key is required: an adapter without it, or with an
   empty list, stops the stol at its start, so no adapter is silently
   told nothing. The owner did not object to that.

7. **The stol's own six are heard as `trace`.** A record posted, refused,
   moved or gone, and a command started or ended, are what the stol
   itself says of a record's way through its weave, and an adapter hears
   them all by the one name `trace`. `stol dash` reads its history from
   them, so an adapter that feeds it hears `trace`.

8. **A call and an adapter stay two words.** The owner: "adapter isn't
   the right name [for the statement]. adapter is how the event gets
   out". A call is in the weave: the weave waits for it, and how it ended
   chooses the way out. An adapter is only in the threading, and stops
   nothing. They share only their packaging: a command, or an address
   handed JSON.

## Chosen by the writer

The owner may change any of these.

9. **The fields every message of the trace carries are written under
   `says`, as `trace`.** 0039's top-level `event: { "fields": [...] }` is
   a declaration and needs a word that is not `event`. It becomes one
   entry of the block that already declares what is said:

   ```json
   "says": { "trace": ["repo", "issue"], "answered": ["model", "usage"] }
   ```

   `trace` there defines what the stol's six carry; no way out may `say`
   it, as the stol says it itself. A weave with no `says`, or with no
   `trace` in it, carries nothing in the six, byte for byte as before
   0039. One block, one rule: everything a weave's records are told under
   is named in `says`, and nothing else declares what is carried.

10. **What a `say` sends out.** One CloudEvent, said just after the
    `moved` of its way out, of the type `stol.record.said`; its `subject`
    is the record's ID, and its `data` holds `say` (the name), `from` and
    `to` (the way taken), and `record`: the fields the name defines, as
    the record is after the move, so after a `take`. Left out, and
    `"record_cut": true` said, past 16 KiB, as 0039 says. A said message
    carries only its own fields, not the trace's. The type is the stol's,
    so no weave can name one of the six, and the name is only in `data`
    (0039, point 12, stands). This is a seventh type, against 0039, point
    8; it is not part of the trace.

11. **The `moved` carries no name any longer.** `data.event` is gone from
    the `moved`, and a way out's fields are no longer added to it: what a
    way out says is its own message. A weave with no `says` says each of
    the six as it did before 0039.

12. **`hears` names `trace`, one of the six types, or a name a way out of
    the weave says.** `stol.record.moved` and the other five types each
    name part of the trace, so what `events` did (decision 0025, point 2)
    is still written: `"hears": ["stol.record.moved"]`. The key `events` is
    refused, in words that say to write `hears`. A name an adapter hears
    that is none of these, one the weave never says, is a fault at the
    stol's start and in `stol check --host`: it would never be told
    anything by it. A name `says` defines and no way out says is one the
    weave never says. A name a way out says that no adapter hears is a
    warning in `stol check --host`, and not a fault: a weave may say what
    one deployment of it does not hear.

13. **A name in `says` is not empty and holds no `.`**, so it can never be
    read as a type. Its fields are a list of strings, as 0039's were.

14. **The weavecode version stays 0.1.** `event` is refused where it is
    written, in words that say to write `say` or `says`, so a weave
    written for 0039 is told what to change at its place, which a new
    version number would not tell it. Nothing is deployed (decision 0044),
    and decision 0040 promised nothing to hold steady. A version changes
    when a weave written for one version would be read, without a fault,
    to mean something else; none is here.

15. **`stol test` checks what was said.** A case may write, beside
    `trace`, `"said": ["answered"]` for a record: the names said for it,
    in order. Left out, what was said is not checked.

16. **The names that say "leaf" are renamed in a change of their own.**
    The words in the documents change with this decision. The threading's
    key `leaves`, the folder `leaves/` beside a weave, and the Rust names
    (`leaf.rs`, `Leaf`) are renamed to `calls`, `calls/` and `call` by
    plan item 35.4, after the Worker's change that rewrites `leaf.rs`
    (34.1) is on `main`. A rename is its own commit (`AGENTS.md`), and
    the threading's key is read by every weave's repository, which follow
    it. Until then the glossary says the key and the folder are the old
    word for a call.

17. **"Trace" widens.** It meant the states one record entered, which a
    case checks (decision 0042). It now means what the stol itself says of
    one record's way through its weave: the six, heard as `trace`. The
    states a case checks are read from the same account, so the two are
    one thing seen from two places, and the glossary says so.

## Open

- **The block's name.** `says` beside `say` may read badly. The writer
  offered `messages` instead; the owner did not choose. `says` is built.

## Not in this decision

- **A `say` that is its own kind of message and may sit elsewhere than a
  way out**, as on a state when it is entered. A `say` is on a way out
  only.
- **One key in the threading for calls and adapters.** They share their
  packaging, not their place (point 8).
- **A toolbox of calls and adapters** that can be listed, with stand-ins
  for testing.
- **Carrying a whole record.** Who hears fetches it (point 4).

## Consequences

- `crates/engine` reads `says` and `say`, and refuses `event`;
  `crates/host` says `stol.record.said`; `cue/weavecode.cue` and
  `schema/weavecode.schema.json` follow. Plan item 35.1.
- `crates/host` reads `hears`, required, and tells each event only to the
  adapters that hear it; `stol check --host` says what is heard and what
  is not; both places, the laptop and the Worker, carry it, as the host
  decides it. `cue/threading.cue` and `schema/threading.schema.json`
  follow. Plan item 35.2.
- The glossary, `specs/stol.md`, the README, the guides and
  `adapters/README.md` say **call** for what a state runs, keep **event**
  for the wire, and retire **leaf** for what a state runs. Plan item 35.3.
- The renames of point 16 are plan item 35.4.
- The design loop weave's repository and `hopecurrent/refine` follow in
  changes of their own: an `event` becomes a `say`, and each adapter
  gains `hears`.
