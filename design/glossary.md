# Stölzl's words

One word for one idea, per `doc-controlled-vocabulary` in the org spec: a
project keeps its own glossary for its own words, and a word that changes here
changes in the code and the docs the same day.

**A new name for an old thing is a defect, not a nuance.** `W-standard-term`:
where the field has a standard term, use it. A project word is allowed only for
something the field has no word for — and then it goes in this table, first.

| word | one meaning | retired |
|---|---|---|
| **stol** | the one word for the program that runs, its binary and the project (decisions 0041, 0043). The program that runs: it reads one weave, holds records and moves them as the weave says; plural stols; "a stol", "the stol"; `stol` is also the binary's name, and that is meant. The project, **Stölzl** in full, named for Gunta Stölzl and written as her name is: this repository, which holds the stol, the hosts, and the example weaves in `examples/`. `stol` is the ASCII shorthand of Stölzl: the binary, the code and every name say it (the repository `hopecurrent/stol`, the crates `stol-*`, the variables `STOL_*`, the requirement ids `STOL-*`, the events `stol.*`). Lowercase always, at the start of a sentence too | "stoe" (decision 0043) and "sto" (decision 0041), for the program that runs, its binary and the project, and "Stoe" with a capital (decision 0041); "Stoelzl" and `stoelzl` for the full name, and "stoelzl." as the events' prefix (decision 0043); "loom" (decision 0033), for the program that runs as for the JSON file or one running gate; "loom" or "loom2" for the whole thing; "the engine" for the whole thing; "core" for anything but the crate; "instance", "domain", "agent", "worker" |
| **builtin** | something the project hands a stol: the HTTP surface, `step`, the record store kinds, discovery, the error types | "plugin", "framework", "library" for the same idea |
| **record** | the thing a stol gates, in whatever shape its table expects. A stol serves the records it holds, each in its state, at `GET /records`, and those of one state at `GET /records?state=`; one record at `GET /records/{id}`, which `PATCH` changes the fields of and `DELETE` lets go of (decision 0044). `/held` is retired | "item", "task", "document" in code |

**record, settled 2026-12-07.** The org glossary gives "record" to a test run's
JUnit XML file. That sense does not occur anywhere in loom2, where the word has
meant the gated thing since the first commit and appears in `RecordSet`, the
`/records` routes, and every seam. Renaming it would buy a dictionary entry and
cost a sweep across code, seams and spec for no behaviour. The collision is
recorded here rather than resolved, and the org table wants one line at its next
pass.
| **table** | the transitions a stol allows. The ways out of one state are tried in the order written and the first open one is taken; the order of states decides nothing (decision 0008) | "rules", "policy", "config", "state machine" |
| **transition** | one row: from, event, guard, to, and the effects it runs. The event is the row's name; a guard that passes is what moves a record. In prose and in a diagram, an **edge** | "step", "rule" |
| **weave** | one file of weavecode, the written plan a stol follows, and what it says: the states and the ways out of each. Data, not code. Not the records, and not stols chained together (decisions 0003, 0022, 0030) | "definition", "draft" (decision 0030), "config", "spec", "schema", "pipeline", "graph", "dag", "flow" |
| **case** | one test of a weave, as one JSON file: the records posted, how each command ends (its **answers**), and where each record must go. `stol test` runs it (decision 0042) | "scenario", "fixture" for the same thing |
| **trace** | the states one record entered, in order, the state it was placed in first: what a case checks, read from the record's log (decision 0042). Also what the stol itself says of a record as it goes: the six events, heard by an adapter as `trace`, and the fields `says.trace` names that they carry (decision 0046, point 17) | "path", "route", "history" |
| **hears** | what an adapter is told: `trace`, one of the six types, or a name a way out of the weave says, listed under its `hears`, which is required. An adapter that hears nothing, or a name the weave never says, stops the start (decision 0046) | `events` on an adapter (decision 0046) |
| **patch** | fields of a held record changed from outside, by `PATCH /records/{id}`: a JSON Merge Patch. It never sets the state: the ways out of the record's state are tried again with the record as it now is. In the record's log with the reason `Patched` (decision 0044) | "update", "edit", "put" |
| **deleted** | said of a held record that `DELETE /records/{id}` made no longer held: it is gone, with the reason `Deleted`, where a record let go says `Gone` (decision 0044) | "removed", "cancelled", "dropped" |
| **weavecode** | the language a weave is written in: JSON, as decisions 0019 to 0021 say, with `"weavecode": 0.1` at the top (decisions 0022, 0025, 0039) | "loomcode" |
| **say** | the one statement of weavecode: `"say": "<name>"` on a way out, said when a record takes it, of a name `says` defines. A notice and a side effect: nothing in the weave reads it or waits for it, and who hears it fetches the record for more (decision 0046) | `event` on a way out (decision 0046) |
| **says** | the block at the top of a weave that defines each name it may say and the fields of the record said with it; it says nothing by itself. `trace` in it names the fields the six carry (decision 0046) | `event` at the top of a weave (decision 0046); "messages" was offered for it and not chosen |
| **weavecode version** | the number a weave says under `weavecode`, which a stol reads only if it is `0.1`, and which `GET /health` replies as `version` (decision 0039) | "weavecode" for the number |
| **threading** | the deployment of one weave: where it runs, its port, where its records are kept, what each command is; and the JSON file that says so for one host (decision 0022) | "deployment" as a project word; "host document" |
| **dressing** | the act of deploying, and the helper scripts and adapters that do it. Not one technical thing (decision 0022) | |
| **state** | where a record is in a weave. A weave names its states under `state`; each has at most one command and the ways out of it, and a record a stol holds is in one state at a time (`cue/weavecode.cue`) | |
| **entry state** | a state a record may arrive in: the weave's start, or any state a sender names (decisions 0014, 0018, 0020) | "trigger", "initial event", "inbox", "default entry state" |
| **input** | the arriving record, as seen for one step by the record it names. Read, never copied (decision 0014) | "event", "signal", "message", "merge" |
| **event** | what a stol says happened to one record: a CloudEvent, of one of the six types decision 0025 lists, told to every adapter the threading names, or `stol.record.said`, what a way out said. It may carry fields of the record the weave names under `says` (decisions 0039 and 0046). Not a word of weavecode: the key `event` is retired there (decision 0046). Not the arriving record, which is the **input**. A **transition**'s row above still calls its name "the event", from the table as it was written before weavecode; that use is older and is not this one | |
| **call** | what a state runs, where a stol touches something that is not a stol: one command, in one of three forms, `run`, `take` or `query`, named in the threading, written in the weave, or found in the `leaves` folder beside it (decisions 0015, 0017, 0018, 0046). A weave has calls, control flow and one statement, `say` | "leaf" (decision 0046: the threading's key `leaves` and the folder `leaves/` keep the old word until item 35.4 renames them), "plugin", "container" (as a kind of call), "tool" |
| **adapter** | who a threading names to be told what a stol says: a command handed each event it hears, or an address each is posted to (decisions 0025, 0046). Not a call: no state runs it, nothing waits for it, and what it does moves no record | |
| **run** | one of the three forms of a call, with `take` and `query`: the key that gives the state its one command. `run` leaves the record as it was, `take` replaces it with what the command printed, `query` brings back JSON for the ways out to read (decisions 0018, 0020) | "invoke", "job", "task" |
| **completed** | the way out of a state with a command, taken when the command ended with status 0 (decision 0023, point 2) | "passed" (decision 0023) |
| **failed** | the way out of a state with a command, taken when the command ended with any other status, a timeout included (decisions 0018, 0021) | |
| **result** | what a call gives back: a record of one of the types its run declares, named by the command with `"result": "<name>"` or picked by its exit status, 0 the first; or `<effect>-failed`, which only the host makes. With an entry state bound it is held there; with none it is the input to the record that ran the effect, and is not kept (decisions 0016, 0017) | "return value", "reply", "response" |
| **names** | a record names at most one existing record: the one it is a reply to or is about, found by its `dependsOn`. A result names the record that ran the effect (decision 0016) | "correlates", "parent" |
| **guard** | the where on an edge: a pure predicate saying when the edge is open, written `when`, or `otherwise` for the last rung. The ways out of one state are a ladder: the first open one is taken. "Condition" is the same thing in prose. Pass, or an error message. Standard term: a guard condition, a predicate | "validator", "checker"; not "predicate", which is what a guard is |
| **effect** | a named side effect a way out runs: `step` returns it as an envelope produced, and the host has a call carry it out (decisions 0013, 0015) | "action", "hook", "callback", "side effect" |
| **error** | the gate's negative reply: a message saying why it did not pass. The verb "refuse" is ordinary English for a machine declining; the *noun* is retired | "refusal", "rejection", "denial", "violation" |
| **failure kind** | which of the four replies a failure gets: input, upstream, local, construction | "class", "category", "severity", "level" |
| **host** | whatever keeps a stol's store, has a clock and a network, and calls `step`: a process with a timer, a Durable Object with an alarm, a test (decisions 0012, 0013). A Worker's Durable Object runs no command: a weave with a state that runs one does not start there (decision 0045) | "runtime", "server", "scheduler" |
| **step** | the one thing a stol does: take what arrived and the time, place and move its records, and return what was produced and when to wake next (decision 0013) | "pass", "tick", "cycle", "deliver" |
| **notification** | a host telling a downstream "I have something new", so that it polls now. It carries no record and may be lost; the verb is **notify** (notify, then pull) | |
| **upstream** | a stol this one polls at `GET /records/{type}?since=` for what it produced, found by its manifest | "parent", "source", "dependency" |
| **manifest** | what a stol declares about itself at `/.well-known/stol.json` | "descriptor", "metadata", "config" |

## check, and why it is not retired

A predicate is a small program that enforces a rule, so **check** is a fair word
for a guard in prose, and this table does not retire it. The org glossary gives
"check" to a program that enforces a rule; a guard is the predicate a stol
carries, and a check may run many guards. Two sizes, one word — that is a
legitimate reading, so `specs/stol.md` keeps its prose. In code the name is `guard`,
because that is the field's word for a predicate in a transition table.

## Words this table does not cover

Anything the field already names well: HTTP, JSON, cursor, idempotent, retry,
rollback. Those are not project words and do not belong here.
