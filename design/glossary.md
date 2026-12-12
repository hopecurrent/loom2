# Stoelzl's words

One word for one idea, per `doc-controlled-vocabulary` in the org spec: a
project keeps its own glossary for its own words, and a word that changes here
changes in the code and the docs the same day.

**A new name for an old thing is a defect, not a nuance.** `W-standard-term`:
where the field has a standard term, use it. A project word is allowed only for
something the field has no word for — and then it goes in this table, first.

| word | one meaning | retired |
|---|---|---|
| **stoe** | one word for two things, by the owner's word (decision 0041). The program that runs: it reads one weave, holds records and moves them as the weave says; plural stoes; "a stoe", "the stoe"; `stoe` is also the binary's name, and that is meant (decisions 0022, 0033, 0041). And the project, **Stoelzl** in full: this repository, which holds the stoe, the hosts, and the example weaves in `examples/`; named for Gunta Stölzl; written `stoelzl` in plain letters (decision 0022). Lowercase always, at the start of a sentence too | "sto", for the program that runs and for its binary, and "Stoe" with a capital, for the project (decision 0041); "loom" (decision 0033), for the program that runs as for the JSON file or one running gate; "loom" or "loom2" for the whole thing; "the engine" for the whole thing; "core" for anything but the crate; "instance", "domain", "agent", "worker" |
| **builtin** | something the project hands a stoe: the HTTP surface, `step`, the record store kinds, discovery, the error types | "plugin", "framework", "library" for the same idea |
| **record** | the thing a stoe gates, in whatever shape its table expects. A stoe serves the records it holds, each in its state, at `GET /held/{type}` | "item", "task", "document" in code |

**record, settled 2026-12-07.** The org glossary gives "record" to a test run's
JUnit XML file. That sense does not occur anywhere in loom2, where the word has
meant the gated thing since the first commit and appears in `RecordSet`, the
`/records` routes, and every seam. Renaming it would buy a dictionary entry and
cost a sweep across code, seams and spec for no behaviour. The collision is
recorded here rather than resolved, and the org table wants one line at its next
pass.
| **table** | the transitions a stoe allows. The ways out of one state are tried in the order written and the first open one is taken; the order of states decides nothing (decision 0008) | "rules", "policy", "config", "state machine" |
| **transition** | one row: from, event, guard, to, and the effects it runs. The event is the row's name; a guard that passes is what moves a record. In prose and in a diagram, an **edge** | "step", "rule" |
| **weave** | one file of weavecode, the written plan a stoe follows, and what it says: the states and the ways out of each. Data, not code. Not the records, and not stoes chained together (decisions 0003, 0022, 0030) | "definition", "draft" (decision 0030), "config", "spec", "schema", "pipeline", "graph", "dag", "flow" |
| **case** | one test of a weave, as one JSON file: the records posted, how each command ends (its **answers**), and where each record must go. `stoe test` runs it (decision 0042) | "scenario", "fixture" for the same thing |
| **trace** | the states one record entered, in order, the state it was placed in first: what a case checks, read from the record's log (decision 0042) | "path", "route", "history" |
| **weavecode** | the language a weave is written in: JSON, as decisions 0019 to 0021 say, with `"weavecode": 0.1` at the top (decisions 0022, 0025, 0039) | "loomcode" |
| **weavecode version** | the number a weave says under `weavecode`, which a stoe reads only if it is `0.1`, and which `GET /health` replies as `version` (decision 0039) | "weavecode" for the number |
| **threading** | the deployment of one weave: where it runs, its port, where its records are kept, what each command is; and the JSON file that says so for one host (decision 0022) | "deployment" as a project word; "host document" |
| **dressing** | the act of deploying, and the helper scripts and adapters that do it. Not one technical thing (decision 0022) | |
| **state** | where a record is in a weave. A weave names its states under `state`; each has at most one command and the ways out of it, and a record a stoe holds is in one state at a time (`cue/weavecode.cue`) | |
| **entry state** | a state a record may arrive in: the weave's start, or any state a sender names (decisions 0014, 0018, 0020) | "trigger", "initial event", "inbox", "default entry state" |
| **input** | the arriving record, as seen for one step by the record it names. Read, never copied (decision 0014) | "event", "signal", "message", "merge" |
| **event** | what a stoe says happened to one record: a CloudEvent, of one of the six types decision 0025 lists, told to every adapter the threading names. It may carry fields of the record that the weave names under `event`, and a way out's `event` may name its move (decision 0039). Not the arriving record, which is the **input**. A **transition**'s row above still calls its name "the event", from the table as it was written before weavecode; that use is older and is not this one | |
| **leaf** | where a stoe touches something that is not a stoe: the command a state runs, named in the threading, written in the weave, or found in the `leaves` folder beside it (decisions 0015, 0017, 0018) | "plugin", "adapter", "container" (as a kind of leaf), "tool" |
| **run** | one of a state's three verbs, with `take` and `query`: the key that gives the state its one command. `run` leaves the record as it was, `take` replaces it with what the command printed, `query` brings back JSON for the ways out to read (decisions 0018, 0020) | "call", "invoke", "job", "task" |
| **completed** | the way out of a state with a command, taken when the command ended with status 0 (decision 0023, point 2) | "passed" (decision 0023) |
| **failed** | the way out of a state with a command, taken when the command ended with any other status, a timeout included (decisions 0018, 0021) | |
| **result** | what a leaf gives back: a record of one of the types its run declares, named by the command with `"result": "<name>"` or picked by its exit status, 0 the first; or `<effect>-failed`, which only the host makes. With an entry state bound it is held there; with none it is the input to the record that ran the effect, and is not kept (decisions 0016, 0017) | "return value", "reply", "response" |
| **names** | a record names at most one existing record: the one it is a reply to or is about, found by its `dependsOn`. A result names the record that ran the effect (decision 0016) | "correlates", "parent" |
| **guard** | the where on an edge: a pure predicate saying when the edge is open, written `when`, or `otherwise` for the last rung. The ways out of one state are a ladder: the first open one is taken. "Condition" is the same thing in prose. Pass, or an error message. Standard term: a guard condition, a predicate | "validator", "checker"; not "predicate", which is what a guard is |
| **effect** | a named side effect a way out runs: `step` returns it as an envelope produced, and the host has a leaf carry it out (decisions 0013, 0015) | "action", "hook", "callback", "side effect" |
| **error** | the gate's negative reply: a message saying why it did not pass. The verb "refuse" is ordinary English for a machine declining; the *noun* is retired | "refusal", "rejection", "denial", "violation" |
| **failure kind** | which of the four replies a failure gets: input, upstream, local, construction | "class", "category", "severity", "level" |
| **host** | whatever keeps a stoe's store, has a clock and a network, and calls `step`: a process with a timer, a Durable Object with an alarm, a test (decisions 0012, 0013) | "runtime", "server", "scheduler" |
| **step** | the one thing a stoe does: take what arrived and the time, place and move its records, and return what was produced and when to wake next (decision 0013) | "pass", "tick", "cycle", "deliver" |
| **notification** | a host telling a downstream "I have something new", so that it polls now. It carries no record and may be lost; the verb is **notify** (notify, then pull) | |
| **upstream** | a stoe this one polls at `GET /records/{type}?since=` for what it produced, found by its manifest | "parent", "source", "dependency" |
| **manifest** | what a stoe declares about itself at `/.well-known/stoe.json` | "descriptor", "metadata", "config" |

## check, and why it is not retired

A predicate is a small program that enforces a rule, so **check** is a fair word
for a guard in prose, and this table does not retire it. The org glossary gives
"check" to a program that enforces a rule; a guard is the predicate a stoe
carries, and a check may run many guards. Two sizes, one word — that is a
legitimate reading, so `specs/stoe.md` keeps its prose. In code the name is `guard`,
because that is the field's word for a predicate in a transition table.

## Words this table does not cover

Anything the field already names well: HTTP, JSON, cursor, idempotent, retry,
rollback. Those are not project words and do not belong here.
