# Stoelzl's words

One word for one idea, per `doc-controlled-vocabulary` in the org spec: a
project keeps its own glossary for its own words, and a word that changes here
changes in the code and the docs the same day.

**A new name for an old thing is a defect, not a nuance.** `W-standard-term`:
where the field has a standard term, use it. A project word is allowed only for
something the field has no word for — and then it goes in this table, first.

| word | one meaning | retired |
|---|---|---|
| **the project**, **Stoelzl** | this repository: the loom, the hosts, and the example drafts in `examples/`. Named for Gunta Stölzl; written `stoelzl` in plain letters (decision 0022) | "loom" or "loom2" for the whole thing; "the engine" for the whole thing; "core" for anything but the crate |
| **loom** | the program that runs: it reads one draft, holds records and moves them as the draft says (decision 0022) | "loom" for the JSON file or for one running gate; "instance", "domain", "agent", "worker" |
| **builtin** | something the project hands a loom: the HTTP surface, `step`, the record store kinds, discovery, the error types | "plugin", "framework", "library" for the same idea |
| **record** | the thing a loom gates, in whatever shape its table expects. A loom serves the records it holds, each in its state, at `GET /held/{type}` | "item", "task", "document" in code |

**record, settled 2026-12-07.** The org glossary gives "record" to a test run's
JUnit XML file. That sense does not occur anywhere in loom2, where the word has
meant the gated thing since the first commit and appears in `RecordSet`, the
`/records` routes, and every seam. Renaming it would buy a dictionary entry and
cost a sweep across code, seams and spec for no behaviour. The collision is
recorded here rather than resolved, and the org table wants one line at its next
pass.
| **table** | the transitions a loom allows. The ways out of one state are tried in the order written and the first open one is taken; the order of states decides nothing (decision 0008) | "rules", "policy", "config", "state machine" |
| **transition** | one row: from, event, guard, to, and the effects it runs. The event is the row's name; a guard that passes is what moves a record. In prose and in a diagram, an **edge** | "step", "rule" |
| **draft** | one file of weavecode: the written plan a loom follows. Data, not code (decisions 0003, 0022) | "definition", "config", "spec", "schema" for the same idea |
| **weave** | what a draft says: the states and the ways out of each. Not the records, and not looms chained together (decision 0022) | "pipeline", "graph", "dag", "flow" |
| **weavecode** | the language a draft is written in: JSON, as decisions 0019 to 0021 say (decision 0022) | "loomcode" |
| **threading** | the deployment of one draft: where it runs, its port, where its records are kept, what each command is. On a laptop it is written in the host document (decision 0022) | "deployment" as a project word |
| **dressing** | the act of deploying, and the helper scripts and adapters that do it. Not one technical thing (decision 0022) | |
| **entry state** | a state a record may arrive in. The definition names them; the host binds each source and record type to one (decision 0014). A host given no host document binds a posted record of a consumed type to the definition's entry state when it names exactly one | "trigger", "initial event", "inbox", "default entry state" |
| **input** | the arriving record, as seen for one step by the record it names. Read, never copied (decision 0014) | "event", "signal", "message", "merge" |
| **leaf** | where a loom touches something that is not a loom: the command that carries out an effect, named in the host document, carried by the run, or found in the `leaves` folder; the effect's record in, one result out; a leaf in the host document binds its `results` to entry states (decisions 0015, 0017) | "plugin", "adapter", "container" (as a kind of leaf), "tool" |
| **run** | a way out's word that it has an effect carried out: the effect's name, its `results` (the record types its command may give, in order), and perhaps the command, `sh`. The way out then waits for a result or the effect's failure (decisions 0016, 0017) | "call", "invoke", "job", "task" |
| **result** | what a leaf gives back: a record of one of the types its run declares, named by the command with `"result": "<name>"` or picked by its exit status, 0 the first; or `<effect>-failed`, which only the host makes. With an entry state bound it is held there; with none it is the input to the record that ran the effect, and is not kept (decisions 0016, 0017) | "return value", "reply", "response" |
| **names** | a record names at most one existing record: the one it is a reply to or is about, found by its `dependsOn`. A result names the record that ran the effect (decision 0016) | "correlates", "parent" |
| **guard** | the where on an edge: a pure predicate saying when the edge is open, written `when`, `unless` or `otherwise`. The ways out of one state are a ladder: the first open one is taken. "Condition" is the same thing in prose. Pass, or an error message. Standard term: a guard condition, a predicate | "validator", "checker"; not "predicate", which is what a guard is |
| **effect** | a named side effect a way out runs: `step` returns it as an envelope produced, and the host has a leaf carry it out (decisions 0013, 0015) | "action", "hook", "callback", "side effect" |
| **error** | the gate's negative reply: a message saying why it did not pass. The verb "refuse" is ordinary English for a machine declining; the *noun* is retired | "refusal", "rejection", "denial", "violation" |
| **failure kind** | which of the four replies a failure gets: input, upstream, local, construction | "class", "category", "severity", "level" |
| **host** | whatever keeps a loom's store, has a clock and a network, and calls `step`: a process with a timer, a Durable Object with an alarm, a test (decisions 0012, 0013) | "runtime", "server", "scheduler" |
| **step** | the one thing a loom does: take what arrived and the time, place and move its records, and return what was produced and when to wake next (decision 0013) | "pass", "tick", "cycle", "deliver" |
| **notification** | a host telling a downstream "I have something new", so that it polls now. It carries no record and may be lost; the verb is **notify** (notify, then pull) | |
| **upstream** | a loom this one polls at `GET /records/{type}?since=` for what it produced, found by its manifest | "parent", "source", "dependency" |
| **manifest** | what a loom declares about itself at `/.well-known/loom.json` | "descriptor", "metadata", "config" |

## check, and why it is not retired

A predicate is a small program that enforces a rule, so **check** is a fair word
for a guard in prose, and this table does not retire it. The org glossary gives
"check" to a program that enforces a rule; a guard is the predicate a loom
carries, and a check may run many guards. Two sizes, one word — that is a
legitimate reading, so `loom.md` keeps its prose. In code the name is `guard`,
because that is the field's word for a predicate in a transition table.

## Words this table does not cover

Anything the field already names well: HTTP, JSON, cursor, idempotent, retry,
rollback. Those are not project words and do not belong here.
