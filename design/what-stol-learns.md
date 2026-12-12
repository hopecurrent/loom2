# What stol learns from Kubernetes and Step Functions

Date: 2026-12-10. Notes from one session with the owner. What the owner
decided is in decisions 0022 and 0023; this file holds the reasoning
around them, and a proposal for the plan at the end. The proposal is not
the plan: `roadmap/stol.md` is.

What is said here of Kubernetes and of AWS Step Functions is from memory,
not from a fresh read of their documents. Check a detail before building
on it.

## What stol is

A weave says where a record may go next. A stol holds records and obeys
the weave. It decides nothing itself: the agents, the scripts and the
people are the clever parts.

Two things happen as a record moves, and both do work:

- A record reaching a state runs that state's command. The owner: "records
  moving through trigger commands even if they don't change - that alone
  do a lot too."
- A command may change the record it is handed. The owner: "i think
  changing a record is ok as a feature."

**Waiting is a place.** Most real work waits on the outside world: a
person, a build, a reply. The owner: "it's such an important place. means
we're just waiting on the outside world, which is often the happy place."
stol lets a record sit in a state for as long as it takes, and answers
"what is waiting here" at `GET /records?state=`. Step Functions has no such view.

## Against Kubernetes

**The same already**

- A command that exits 0 succeeded; any other status is a failure.
- A command has a time limit.
- The store hands out the ID.
- `take` is a lease, which Kubernetes also has under that name.
- `completed` (decision 0023) is the word Kubernetes shows for a container
  that exited 0. Its pods and Step Functions say `Succeeded`.

**Different, and taken** (decision 0023)

- A reason and a message with every change, and events that say what
  happened.
- A version on every file.
- A reply that says the process is running and what it is.
- What the system knows of a thing kept apart from what the sender wrote.
  Kubernetes calls the halves `spec` and `status`. In stol the split is
  only for stol's own facts; a command may still change the record.

**Different, and put off**

- Watching: a client told of a change as it happens.
- Labels and selectors: asking for only the records where something holds.

**Different on purpose**

- Kubernetes pushes the world toward a wished-for state, for ever. stol
  moves a record once for each outcome and stops.

## Against Step Functions

Step Functions is the nearer relative. Its language is JSON: a start
state, named states, and each state says where to go next.

| Step Functions | weavecode |
|---|---|
| `StartAt` | `start` |
| `Choice`, with a default | `when`, `otherwise` |
| `Wait`, and timeouts | `after` |
| a task that hands out a token and waits to be called back | `take` |
| `Retry`: attempts, interval, backoff | not written yet; taken by decision 0023 |
| the history of one run, as a fixed list of events | not built; a model for the event names |
| `Comment` | taken by decision 0023 |

Not taken: its rules for which part of the data a state sees, and
branches that run side by side.

Where stol differs: a record may wait in a state for as long as it takes,
may be posted straight into any state, and may be listed by where it is.
stol runs on a laptop with nothing else installed.

## What people hate, and what stol does about each

| what people hate | where it comes from | what stol does |
|---|---|---|
| A typo is accepted and does nothing | Kubernetes long ignored a field it did not know | An unknown word in a weave is a read error that says what to write. The owner: "this seems good to try and prevent." Keep it so for every new word, and for a threading |
| "OK" that is not OK | Applying a file only records a wish. Something else acts on it later, so the command says "created" while the thing it made cannot start | See below |
| The reason is buried | The status names the symptom, and the cause is in another place that is soon emptied | See below |
| Mountains of configuration, then templates on top | Many kinds of file, each with required parts | One weave, one threading. No templating |
| Too much to learn before the first thing runs | Many ideas, all needed at once | A weave of three states runs with one command |
| Rules for which data a state sees | Step Functions has four settings that overlap | A command is handed the whole record |
| It cannot be run on a laptop | Step Functions is a service | The laptop host is the one the tests run |
| A small limit on the size of the data | A service's limit | Say stol's limits where they are met. Not checked today |
| Files that worked are broken by an upgrade | Old versions are retired | The version in a weave: an old weave is read as its version says, or refused in words |
| Granting each part leave to reach the others | A cloud of many services | One process, one port. Who may post is not built |

### "OK" that is not OK

The owner asked how it comes up. In Kubernetes a deploy goes green
because the file was accepted. Minutes later the thing it describes is
found not to start: the program it names does not exist, or cannot be
fetched. The person who made the mistake has moved on, and nothing tells
them.

In stol the same disease would look like this, and each has a cure:

- **A weave names a command that is not there.** If that is found only
  when a record reaches the state, it is the Kubernetes mistake. The cure:
  a stol refuses to start when a command its weave names cannot be found.
  Whether the hosts do this today was not checked.
- **A way out goes to a state the weave does not have.** Refused when the
  weave is read.
- **A deploy that put up the wrong weave.** The health reply carries the
  weave's name and a fingerprint of the file, so a deploy script can tell.
- **A post is answered 201.** That is honest: it means the record is held,
  not that its command worked. Where it is now is one question away.

The rule: say no at the moment the mistake is made, to whoever made it.

### The reason is buried

The owner: "fail early, fail often. how is that the system's fault". The
failing is not the fault. The fault is in how it is reported:

- The status is a word for the symptom. `CrashLoopBackOff` means "it keeps
  dying and I keep starting it again". It does not say why it died.
- The why is somewhere else: in the output of a run that is already gone,
  or in an event that is deleted after an hour.
- Trying again by itself hides the first failure under the later ones.

What stol does:

- Every command's exit status and what it wrote to stderr stay with the
  record, in order, for as long as the record lives: its whole log
  (decision 0024). The owner: "it's whole 'log' stays with it".
- A retry keeps the last failure's message and the count. Nothing is
  tried again unless the weave says so.
- A reason is one of a short fixed list of words. A message is plain
  words.

## Events, adapters and watching

stol moves the records, so stol knows when one moves, and people want to
know. The owner: "events first, I agree. but - no list. adapters."

- A stol says what happens as events: a record was posted, a record
  moved, a command started, a command ended, a record was refused.
- stol keeps no list of events and serves none. An adapter takes them and
  does what it likes: the simplest is a script that appends each to a
  file. The first real one writes to ClickHouse.
- An adapter may ask for only some kinds of event.
- An event may be lost. The owner: "if you care, wire a backup in your
  adapter".

An adapter is close to a command: a program handed an event on its stdin.
A Worker has no shell, so on Cloudflare an adapter is an address that is
posted to. ClickHouse takes rows over HTTP, so the first adapter serves
both hosts.

**Watching.** It is not discouraged: Kubernetes is built on it. The lesson
from there is that a watch is a quicker way to hear news and never the
only way, because a connection drops and the watcher must ask what it
missed. With no list in stol, the place to ask is wherever an adapter put
the events. A Claude Code session cannot hold a connection open between
turns, so it would read that place too.

## The threading stays outside the weave

The owner wondered whether a weave might hold its threading, or name it.
Not taken:

- One weave runs unchanged on a laptop and on Cloudflare. Ports, storage
  and secrets differ in each.
- A weave may come from someone else. It should not say which programs
  run on your machine.
- A stol is already handed one file, the threading, and it names the
  weave.

## Health

The owner: "minimal though. process is running. possibly version,
capabilities? … probably that I just deployed what I thought I did". One
stol runs one weave. The reply says: running; which build of stol; the
weave's name and a fingerprint of its file. No capabilities until
something needs them.

## A proposal for the plan

The owner: "not sure I really need any of it now, besides telemetry". So
telemetry is first and alone, and the rest is listed in the order it
would be worth doing. Sizes are guesses.

**Now**

| item | what | size |
|---|---|---|
| A.1 | The owner settles the events: their names, what each carries, the list of reasons | XS, the owner's |
| A.2 | The laptop host says each event to the adapters its threading names, each a command handed the event; an adapter may name the kinds it takes; a failed adapter stops nothing | S |
| A.3 | An example adapter that appends to a file, and one that writes to ClickHouse, with the table it writes to | S |
| A.4 | The Worker host says each event to the addresses its threading names | S |

**Next, when a deploy is near**

| item | what | size |
|---|---|---|
| B | One sweep: the names of decision 0022, and `completed` | M |
| C | A weave says its weavecode version; the store says its format; an old one is refused in words | S |
| D | The health reply | XS |
| E | The laptop host saves a record and its post's ID in one write, so a crash between them cannot place a record twice | XS |
| F | A stol refuses to start when a command its weave names cannot be found | XS |
| G | The Worker is run on a laptop, and what breaks is fixed | M |
| H | One script deploys; a button on GitHub runs it. Needs the owner's word to add a file under `.github/` | S |

**Usability**, asked for by the owner on 2026-12-10: say no at the moment
the mistake is made, to whoever made it, and keep the reason where it
will be looked for.

| item | what | size |
|---|---|---|
| U.1 | A stol refuses to start when a command its weave names cannot be found. Check first what the hosts do today | XS |
| U.2 | An unknown word in a threading is a read error that says what to write, as in a weave. Check first what is done today | XS |
| U.3 | `stol check`: read a weave and its threading and say everything wrong with them, without starting. For a person, a script, or an agent that wrote the weave | S |
| U.4 | A record keeps its log: every command's exit status and stderr, in order (decision 0024). After I | M |
| U.5 | stol's limits are written down and said in words where they are met: the size of a record, of a log, of a post | S |

**Later**

| item | what | size |
|---|---|---|
| I | stol's facts sit beside the record: its ID, state, when it arrived, its log, the tries. U.4 needs it, so it may come sooner | M |
| J | `retry` in weavecode. After I, which keeps the count | S |
| K | A weave may carry a comment | XS |
| L | Watching, and labels | not sized |

**Already in the plan, still waiting:** the spec catch-up (22.25), the
docs catch-up (22.26), and the split of the engine from the parts around
it (22.35, which waits on the owner).
