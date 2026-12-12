# stol specification

> **Moved here on 2026-12-09.** This file was `loom.md` at the top of the
> org's spec repository (`hopecurrent/spec`), last committed there at
> `f5e51b2`. It specifies this repository's program and nothing else in the
> org, so it now lives here, as `specs/loom.md` then and `specs/stol.md` now. Two things changed in the
> move and nothing else: this note was added, and the requirement `LOOM-walk`
> was removed at the owner's word the same day, because `walk()` is being
> deleted (`design/work/20.1-delete-the-walk-generation.md`). The `spec`
> submodule still holds the old copy until its pin moves past the commit that
> deletes it there; this file is the current one.
>
> 2026-12-09: §2.8 added for decision 0018 (item 22.2).
>
> 2026-12-09: §2.10 added for decision 0019 (item 22.28).
>
> 2026-12-11: the requirement ids were `LOOM-*` until item 23.23c, which
> named them `STOL-*`; nothing else changed. A brief, a decision or a
> finding written before then cites `LOOM-x`, which is `STOL-x` here, and a
> test named `looms_x_…` then is `stol_x_…` now.
>
> 2026-12-11: the program that runs is a **stol**, where this file said
> "loom" (decision 0033), and the file, `specs/loom.md` until then, is
> `specs/stol.md`. Words only: no requirement and no id changed.
>
> 2026-12-11: §2.10 for decision 0039 (item 31.1): `STOL-words` has
> `event`, `name` and `fields`, `STOL-state-only` lets an `event` name a
> field, and `STOL-carry` is new.

> 2026-12-12: §2.11 added for decision 0042 (item 32.1): `STOL-test`.
>
> 2026-12-12: §2.4 for decision 0044 (item 33.1): `STOL-http-held` is
> `GET /records` and its `?state=`, and `/held` is removed;
> `STOL-patch`, `STOL-delete` and `STOL-http-weave` are new.
>
> 2026-12-12: §2.10 and §2.11 for decision 0046 (item 35.1): `STOL-words`
> has `says` and `say` in place of `event`, `name` and `fields`;
> `STOL-carry` reads `says.trace`; `STOL-say` is new; `STOL-test` checks
> `said`.
>
> 2026-12-12: §2.10 for decision 0046 (item 35.2): `STOL-hears` is new.
>
> 2026-12-12: §1 and §2.7 for decision 0046 (item 35.3): what a state runs
> is a **call**, once a leaf. `STOL-leaf` keeps its id, as tests cite it.

A stol is a mechanical gate: it consumes records, checks them against a
declared set of rules, and produces records that become input for other stols.
Several stols together form a weave — a directed graph with no central
orchestrator. The graph may have cycles.

## 1. Concepts

| term | definition |
|---|---|
| stol | one state machine instance with a transition table |
| weave | a directed graph of stols connected by record type matches |
| record | a typed payload with a state |
| envelope | a record wrapped for transport: id, type, producedBy, producedAt |
| transition | a row in a DFA table: from, event, guard, to, effects. The event is the row's name |
| entry state | a state a record may arrive in; the weave names them and the host binds each source and type to one |
| input | the arriving record, as read for one step by the record it names |
| guard | a pure predicate: `(record, input, params, now) → error string or pass` |
| step | the one function of the engine: `(arrivals, now) → (produced, an outcome per arrival, next wake time)` |
| host | what calls `step`, does the IO and keeps the records: a binary, a Worker |
| weave | everything that makes one stol that stol: its states and their ways out, its entry states, what it consumes and produces. Data |
| threading | what a host is told about where things are, as data |
| effect | something a transition asks for, returned from `step` for the host to carry out |
| call | where a stol touches something that is not a stol: the command that carries out an effect, written `run`, `take` or `query`; once "leaf" |
| run | a transition's word that it has an effect carried out: `run(effect, [results])` |
| result | what an effect's command gives back: a record of one of the types its run declares |
| failure | the record that says an effect's command broke, `failed(effect)`; only the host makes it |
| notification | a host telling a downstream stol that it has something to read; it carries no record |

## 2. Requirements

### 2.1 Engine

**`STOL-guard`.** A guard MUST be a pure function returning `Option<String>`.
`None` means pass; `Some(reason)` means an error. A transition with no guard
MUST always pass.

**`STOL-guard-all`.** The `all(...guards)` combinator MUST pass only when
every guard passes, short-circuiting on the first error.

**`STOL-guard-any`.** The `any(...guards)` combinator MUST pass when at least
one guard passes.

**`STOL-guard-not`.** The `not(guard)` combinator MUST invert: pass becomes
an error, an error becomes pass.

**`STOL-effects`.** A transition MAY name effects. The engine MUST NOT
perform an effect that reaches outside the stol; it MUST return it from `step`
as something produced, in declaration order, for the host to carry out.

Overtaken in part by decision 0019; removed in 22.25.

### 2.2 Envelope

**`STOL-envelope-fields`.** Every envelope MUST carry: `id`, `type`,
`schemaVersion`, `producedBy`, `producedAt`, `dependsOn`, `record`.

**`STOL-envelope-poll`.** A stol MUST serve, for a record type and a
timestamp, the envelopes of that type it produced after the timestamp. What
it serves to be polled MUST be only what it produced, and never a record it
holds. A stol that reads another MUST be given only what the other produced.

Overtaken by decision 0019; removed in 22.25.

### 2.3 Manifest

**`STOL-manifest`.** Every stol MUST serve its manifest at
`/.well-known/stol.json` with: `name`, `id`, `consumes`, `produces`, `gate`,
`endpoint`.

### 2.4 HTTP

**`STOL-http-manifest`.** `GET /.well-known/stol.json` MUST return the
manifest.

**`STOL-http-poll`.** `GET /records/{type}?since=<ts>` MUST return the
envelopes of that type the stol produced after the timestamp
(`STOL-envelope-poll`). It MUST NOT return a record the stol holds, also when
the stol holds records of a type it produces.

Overtaken by decision 0019; removed in 22.25.

**`STOL-http-held`.** `GET /records` MUST return every record the stol
holds, as it stands now, each as `{"id","state","since","record"}`: the ID
it is held under, its state and the time it entered that state beside it,
in the order each was first held (decision 0044). `GET /records?state=<s>`
MUST return only the records in that state, and MUST refuse a state the
weave does not have as `POST /records?state=` refuses one
(`STOL-side-channel`), saying no event. `/held` MUST NOT be served: it is
answered as any path a stol does not serve. A downstream does not poll it.

**`STOL-patch`.** `PATCH /records/{id}` MUST lay its body, a JSON object,
over the record held under that ID as a JSON Merge Patch (RFC 7396): a
field given is set, a field given as `null` is removed. It MUST NOT set
the record's state, the ID it is held under or the time it entered its
state. After it the stol MUST try the ways out of the record's state
again, with the record as it now is, and take the first that is open
(`STOL-ladder`), starting the command of a state entered (`STOL-verb`).
The patch, and the move when there is one, MUST be in the record's log,
the patch with the reason `Patched`. The reply MUST be the record as
`GET /records/{id}` gives it after that. It MUST be refused, with nothing
changed: 404 for a record not held, as a `GET` of it; 400 for a body that
is not a JSON object; 415, 413 and 400 for a body a post would be refused
for; 409 for a record whose state's command is running. The same
behaviour MUST hold in every place (decision 0035).

**`STOL-delete`.** `DELETE /records/{id}` MUST make the record held under
that ID no longer held, and reply 204; a record not held MUST be refused
as a `GET` of it. The stol MUST say it gone with the event a record let
go is said with (`STOL-gone`), its reason `Deleted`. A record whose
state's command is running MUST be deleted all the same: the ending of
that command, when a place says one, MUST move nothing, MUST NOT count as
a failure and MUST NOT be said `ended`; a place that can end the command
SHOULD end it. The post's `Idempotency-Key` MUST still name the ID the
record was held under (`STOL-arrival`).

**`STOL-http-weave`.** `GET /weave` MUST return the weave the stol runs,
the bytes it was handed, as JSON, and only to a request that carries the
token when the stol has one.

**`STOL-http-submit`.** `POST /records` MUST ingest an envelope. Duplicate
IDs MUST be idempotent.

**`STOL-http-notify`.** `POST /notify` with the body `{"from": <endpoint>}`
MUST always be accepted, with the same reply whoever sent it and whatever the
body, so the reply says nothing of what the stol polls (`STOL-notify`).

Overtaken by decision 0019; removed in 22.25.

### 2.5 Step

**`STOL-step`.** The engine MUST offer one function, `step`: given the records
that arrived and the time now, and how each command it started ended, it
returns the records produced, an outcome for each arrival, and the time at
which it next needs to be called. The engine MUST NOT do IO and MUST NOT
read a clock: polling upstreams, serving requests, keeping time and storing
records belong to the host (`STOL-host`).

**`STOL-step-record`.** For one record, a step MUST depend only on the record,
the time it entered its state, the arrival about it if there is one, how the
record's command ended, when it has, and the time now. It MUST NOT depend on
any other record. The engine MAY ask the store for only three things: the
record an arrival is about, the record an exit is about, and the records whose
wake time has passed.

**`STOL-ladder`.** For each record it moves, a step MUST try the transitions
out of the record's state in the order they are written and take the first
whose guard passes. If none passes the record stays where it is, which is not
an error. A step MUST NOT fail because two guards pass for the same record.
The order in which states are written MUST NOT matter; only the order of the
transitions out of one state does. A step MUST take at most one transition
per record. A stol MUST NOT need any strategy beyond its table to choose which
transitions to try.

**`STOL-timeout`.** A transition MAY be conditioned on how long the record has
been in its state. The engine MUST record the time a record entered its
state, and MUST include in the next wake time the earliest moment such a
transition can open. A state MAY have no such transition; a record MAY stay
in a state indefinitely. The engine MUST NOT treat any state differently
because of its name.

**`STOL-arrival`.** An arrival MUST carry an identity. An arrival whose
identity is already held MUST change nothing: no step is taken and it is
shown to no record. A record is never changed by a later arrival of the same
identity.

Overtaken by decision 0019: it moves to the host. Removed in 22.25.

**`STOL-entry`.** A weave MUST name the states a record may arrive in.
The host MUST bind each source of records, and each record type from it, to
one of them. A weave MUST NOT name an upstream. A record posted or
polled from a source and of a type with no binding MUST be refused. A result
with no binding is not refused: it is an input and is not held
(`STOL-result-input`). Any other arriving record is held under its own
identity in the state bound for it.

Overtaken in part by decision 0019; removed in 22.25.

**`STOL-input`.** A record MAY name one existing record; naming something a
record produced names that record. When a record arrives, the engine MUST try
its own ways out when it is held, and, if the record it names is held, MUST
try that record's ways out once with the arriving record as the input; a
result is the input only to the stay that ran its effect
(`STOL-result-input`). A guard MAY read the input. The engine MUST NOT copy
any part of one record onto another, MUST NOT replace a held record, except
as `STOL-take` says, and MUST NOT keep anything about an input on the record
it was shown to.

Overtaken by decision 0019; removed in 22.25.

### 2.6 Host

**`STOL-host`.** A host calls `step` when a record arrives and when the wake
time it was last given passes, and stores what `step` returns. A host MUST
NOT hold stol logic: it MUST NOT choose transitions, evaluate guards or move
a record from one state to another. Binding sources to entry states
(`STOL-entry`) and reading a command's result against its run
(`STOL-result`) are the host's. A host MAY call `step` more often than
needed, and MAY miss one; neither changes where records end up. After a
crash a host MUST be able to resume from its store alone.

**`STOL-writer`.** At any moment at most one `step` MUST be writing a given
record. A stol MAY run in more than one place provided that holds.

**`STOL-notify`.** A host MAY notify a downstream stol that it has something
to read, when a step produced something the downstream could poll. A
notification MUST carry no record: it says only who sent it, by its
endpoint. A notified host MUST poll the upstream the notification is from,
when that endpoint is one of its upstreams, and MUST do nothing otherwise.
Records MUST travel only by the poll (`STOL-envelope-poll`); a notification
only asks for a poll sooner. A notification MAY be lost and is not sent
again; a host MUST NOT depend on one arriving, and the regular poll is the
floor that brings the record then.

Overtaken by decision 0019; removed in 22.25.

**`STOL-start`.** A host MUST be able to start a stol from its weave
alone. A threading is for where things are: the upstreams, the entry
state each source's records arrive in (`STOL-entry`), where the stol serves,
where its records are kept, whom to notify, and a command for an effect when
it names one (`STOL-command`).

### 2.7 Effects, calls and results

**`STOL-leaf`.** Where a stol touches something that is not a stol, an
effect MUST be carried out by a call, and a call is a command. Anything else
that does work for a weave is a stol, reached as any stol is: by its
endpoint, through records. The host MUST give the command the effect's record
on its standard input, and MUST end it when its time limit passes. Where a
command runs is the host's: a weave and a threading MUST NOT say
it, and one threading MUST run unchanged on every host. A command
MAY run more than once for one effect.

**`STOL-worker-requests`.** A Worker makes requests and runs no command
(decision 0045). A Worker MUST NOT start a weave that has a state whose
command's leaf is a command, and MUST NOT start a container for one: the
start MUST fail with one message that names every such state, its verb and
its command, and says to deploy the weave to a place that runs commands.
`scripts/deploy <directory> cloudflare` MUST refuse such a weave in the
same words before anything is run, and `stol check --host` MUST say it for
a threading with a `wrangler.jsonc` beside it. A weave whose every state's
leaf is a request, or that has no command, MUST run on a Worker as on any
other place. This is the one place where `STOL-leaf`'s "one threading MUST
run unchanged on every host" does not hold.

**`STOL-run`.** A transition that runs an effect MUST declare the results its
command may give: `run(effect, [results])`. Each result is a record type the
weave names. Two runs of one effect MUST declare the same results. A run
that declares no result is not waited for. A result, and a failure, MUST
reach the stol as an arrival, through `step`, as any record does.

Superseded by decision 0018; removed by item 22.25 once nothing cites it.

**`STOL-failed`.** A command that broke MUST give its effect's failure,
`failed(effect)`, and no result. A command has broken when it crashed, gave
something that is not one of its run's results, or was still running when
its time limit passed. A failure MUST be made only by the host: nothing a
command gives, and no record posted or polled, MUST be read as one. A
weave MUST NOT name a failure as a result.

Superseded by decision 0018; removed by item 22.25 once nothing cites it.

**`STOL-construct`.** Building a stol MUST be refused when:

- a transition runs an effect and the state it leads to does not wait for
  every result the run declares;
- a transition runs an effect and the state it leads to does not wait for
  `failed(effect)`;
- a condition waits for an arrival that no run declares and no entry state
  receives;
- two runs of one effect declare different results.

The first two do not apply to a run that declares no result.

**`STOL-command`.** A host MUST take an effect's command from the first of
these that has one: the threading, when it names a command for the
effect; the weave, when the run carries its command (`sh`); the file
named for the effect in the `leaves` folder beside the weave. A host
MUST NOT look for an effect's command on the machine's command path.

**`STOL-result`.** What a command gives MUST be read as one of its run's
results, or as the effect's failure (`STOL-failed`). A command that prints a
record MUST name its result in it with a top-level `"result"`; one whose run
declares a single result need not. When a command prints nothing, its exit
status MUST pick its result: status 0 is the first result its run declares,
1 the second, and so on. A status with no result at its place is the effect's
failure (`STOL-failed`). A command whose run declares no result and that
does not break gives nothing. The host MUST give the command the record that
ran the effect, and, when an arrival opened the transition that runs it, that
arrival as its input.

Superseded by decision 0018; removed by item 22.25 once nothing cites it.

**`STOL-result-input`.** A result MUST be the input to the record that ran
its effect (`STOL-input`). A result the host binds to an entry state MUST
also be held there as a record of its own, and goes its own way
(`STOL-entry`). A result with no entry state bound MUST NOT be kept: nothing
is stored for it. A result MUST be the input only during the stay that ran
its effect: from the moment the record entered the state the transition that
ran the effect led to, until it leaves that state. A result that arrives
after that, a repeat included, MUST be shown to no record; a bound result is
still held.

Superseded by decision 0018; removed by item 22.25 once nothing cites it.

**`STOL-trust`.** A weave is data, with or without commands in it. A
host MUST run every weave it is given the same way, whatever the
weave carries and wherever it came from. A weave is not made safe
by leaving its commands out: it can run any command a host has for its
effects, with records of its choosing.

*Informative.* Running a stol runs commands. Do not run a stol you do not
trust.

### 2.8 Commands

**`STOL-verb`.** A state MAY have one command, and MUST NOT have more than
one. A command is run with one of three verbs, which differ only in what is
done with what comes back: with `run` the record is not changed, and the ways
out may test the exit status; with `take` the record is replaced by what the
command printed (`STOL-take`), and the ways out may test the exit status and
the new record; with `query` the record is not changed, and the ways out may
test the exit status and what came back (`STOL-query`). What a command hands
back MUST NOT be stored, held in a state, or served: it is never a record.

**`STOL-exit`.** The ways out after a command are taken by how it ended:
completed when its exit status is 0, failed for any other. A command that
crashed, could not be started, or was still running when its time limit
passed has a non-zero exit like any other; the engine has no other idea of a
broken command. An exit MUST count only for the stay that started the
command: once the record has left that stay, the exit is shown to nothing.

**`STOL-take`.** A `take` MUST replace the record only on exit status 0. On
any other status the record is as it was. The stol does the replacing; the
command only prints.

**`STOL-query`.** What a `query` brings back MUST be shown to the ways out of
the record's state for the one try after the command ended, and then be gone:
nothing of it is kept.

**`STOL-gone`.** When a command ends the way for which its state has no way
out written, the record MUST NOT be held any longer, and nothing goes out for
it. Nothing is assumed in place of the way out not written.

### 2.9 Weave

**`STOL-weave-no-orchestrator`.** stols MUST discover each other through
manifests. No central orchestrator.

Overtaken by decision 0019; removed in 22.25.

**`STOL-weave-cycle`.** A weave MAY have a cycle: stols MAY consume each
other's records, directly or through others. A stol MUST start, and keep
running, while an upstream cannot be reached.

Overtaken by decision 0019; removed in 22.25.

**`STOL-weave-reverify`.** Every stol MUST re-verify every record it
receives. No stol MUST trust an upstream's gate.

Overtaken by decision 0019; removed in 22.25.

### 2.10 Weavecode

**`STOL-alone`.** A record MUST move only by its own table and the commands
of its own states. A record MUST NOT name another record or be its input.

**`STOL-state-only`.** The engine MUST read nothing of a record but its
`state`, unless a condition or `says` in the weave names a field. It MUST read
nothing of an envelope. The ID a record is held under is the store's to hand
out, and the engine MUST NOT look inside it.

**`STOL-number`.** A command MUST be known by a number the stol hands out.
`step` returns the number with the command, and the host MUST report how a
command ended by that number alone. A weave MUST NOT name the number,
and the host MUST NOT be told which record the command is for.

**`STOL-stdin`.** A command MUST be handed the record on its standard input.

**`STOL-words`.** The language MUST have these words and no other: `start`;
`state`, `move`, `go`, `when`, `otherwise`, `after`; `run`, `take`, `query`,
`completed`, `failed`; `field`, a comparison (`eq`, `ne`, `lt`, `le`, `gt`,
`ge`), `all`, `any`, `not`; `says`, `say`. It MUST be written as
JSON (decision 0020). `event` MUST be refused where it is written, at the
top or on a way out, in words that say to write `says` or `say`
(decision 0046). A weave MUST say its weavecode version at its top,
`"weavecode": 0.1`, and a stol MUST refuse a weave that says none or any
other, `1` included (decision 0025, point 12; decision 0039, point 17).

**`STOL-carry`.** A weave MAY name fields of its records under `says`, as
`"says": { "trace": [...] }`: the fields every event of the trace (the
six) carries (decisions 0039 and 0046). A field is named by its name at
the record's top level. Every event of the trace MUST carry, in
`data.record`, the fields `says.trace` names that the record has, with
their values whole, as the record is when the event is said: a `moved`,
an `ended` and a `gone` after a `take`. `refused` MUST carry them from
what was posted. A named field the record has not MUST be left out, and
`record` MUST be left out when it would be empty. When the named fields
write as more than 16 KiB of JSON, `record` MUST be left out of that event
and `data` MUST say `"record_cut": true`; the record itself is not
touched. A weave with no `says` MUST say each event as it did before
decision 0039, byte for byte.

**`STOL-say`.** A weave MAY define, under `says` at its top, each name it
may say and the fields of the record it is said with; a name MUST NOT be
empty or hold a `.`. A way out MAY have `"say": "<name>"`. A stol MUST
refuse a weave whose way out says a name `says` does not define, or says
`trace`, each a fault at its way out (decision 0046). When a record takes
a way out that says a name, the host MUST say, just after the `moved` of
that move, one event of the type `stol.record.said`, whose `subject` is
the record's ID and whose `data` holds `say`, the name, `from` and `to`,
the way taken, and `record`, the fields `says` defines for the name that
the record has, after the move, cut as `STOL-carry` cuts it. It MUST carry
no field of `says.trace` it does not name itself, and the `moved` MUST
carry no name. Nothing in the weave reads what is said, and no way out
is chosen by it.

**`STOL-hears`.** Each adapter a threading lists MUST say what it hears,
as `"hears": [...]`, a list that is not empty, each name in it `trace`,
one of the six types, or a name a way out of the weave says (decision
0046). The host MUST tell each event only to the adapters that hear it:
an event of the six to an adapter that hears `trace` or its type, and a
`stol.record.said` to one that hears its `say`. A stol MUST NOT start
with an adapter that hears nothing, that writes `events`, or that hears a
name no way out of its weave says; the words MUST name the adapter or
the key. `stol check --host` MUST say each of these as a fault of the
threading, in its own file, and MUST warn, at the way out, of a name a way
out says that no adapter hears.

**`STOL-side-channel`.** A sender MAY name the state a record is placed in,
and a record sent with no state named MUST be placed at the start. A record
sent to a state the weave does not have MUST be refused, and nothing
held. Nothing declares which states a sender may name, and the weave
MUST have no word for it (decision 0020).

**`STOL-no-produce`.** A stol MUST NOT produce records. Nothing in the
language says that a record leaves: a record reaches a receiver only because
a state's command sent it.

### 2.11 Tools

**`STOL-test`.** `stol test <case file or folder>…` MUST run each case on
the host in process, over a store in memory: it MUST NOT listen, start a
process, read a clock, tell an adapter or write a file (decision 0042). A
case is one JSON file with `why`, `post`, `answers`, `expect` and, when it
names its weave, `weave`; a key it does not know MUST be refused, and each
record posted MUST have an `id`. A command the host says to start MUST be
ended at once as `answers.<command>.<id>` says for that call: `set` laid
over the record and printed, `post` posted to the same stol, `stderr`, and
`exit`, 0 when left out. A call with no answer left MUST fail the case and
be said by the command, the call and the record. When no command waits and
the host asked to be woken, the time MUST be set to the time it asked for
and the host woken, so a way out `after` is taken with no wait. A case
that has not settled after 1000 steps MUST fail and say so. A record
passes when its trace, the states it entered in order, is `expect.<id>.trace`
and it holds each field of `expect.<id>.record`, and, when
`expect.<id>.said` is written, the names said for it (`STOL-say`) are
those, in order (decision 0046). It MUST print one line a
case, `ok` or `not ok`, each record's trace under it, the trace wanted
beside one that differs, and for each weave the ways out no case took, each
told by its state, how it opened and its target; `--json` MUST say the
same as one object. It MUST exit 0 when every case passed, 1 when one did
not or a weave has faults, which are printed as `stol check` prints them
and whose cases are not run, and 2 when a case or a weave could not be
read.
