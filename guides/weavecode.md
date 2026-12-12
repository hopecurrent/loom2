# Weavecode

Weavecode is the language a weave is written in: JSON. A weave is one
file of it, data and not code: the states a record may be in, the ways
out of each, and the one command a state may run. A weave's file ends in
`.stol.json`.

## An example

Say you're hiring. An application goes through stages: received, phone
screen, interview, offer. The interview only happens if the phone screen
passed. The offer only goes out if the panel approved and the references
came back. Written as a weave, that is:

- **The states.** `received`, `screened`, `interviewed`, `offered`,
  `rejected`. A record, the application, is always in exactly one.
- **The ways out.** From each state, the ways a record may leave it, each
  behind the condition that opens it, tried in the order written. The
  first open one is taken.
- **The commands.** A state may run one command, handed the record. How
  the command ended picks the way out: `completed` when it ended with
  status 0, `failed` when it did not.

A record cannot reach `offered` except by a way out the weave writes, and
every move is kept in the record's log, with the time, the reason, and
what each command said.

This is the weave of [`examples/issues/`](../examples/issues), whole. It
takes an issue in and checks that it follows a format:

```json
{
  "weavecode": 0.1,
  "start": "posted",
  "state": {
    "posted": {
      "run": "validate",
      "move": [
        { "completed": "accepted" },
        { "failed": "rejected" }
      ]
    },
    "accepted": {},
    "rejected": {}
  }
}
```

## The top of a weave

| key | what it says |
|---|---|
| `weavecode` | the weavecode version, `0.1`. Required: a weave that says any other, `1` included, is refused |
| `start` | the state a posted record is placed in. A post may name another, `POST /records?state=<state>`, and a state the weave does not have is refused |
| `state` | the states, by name. Each may have one command and its ways out |
| `event` | `{ "fields": ["repo", "issue"] }` names fields of the record that every event about it carries, as `data.record` |
| `$schema` | the address of the JSON Schema, for an editor; a stol does not read it |

## A state's command

A state may have one command, under one of three keys. The command is
handed the record on its standard input.

| key | what it does |
|---|---|
| `run` | runs the command and leaves the record as it was |
| `take` | replaces the record with what the command printed, on exit 0 only |
| `query` | brings back JSON the ways out after it may read, as `{ "query": … }` |

Where the command itself is found is the threading's business:
[running a stol](running-a-stol.md#where-a-command-is-found).

## The ways out

A state's ways out are under `move`, tried in the order written. The
first open one is taken.

| way out | when it is open |
|---|---|
| `{ "completed": "<state>" }` | the command ended with status 0 |
| `{ "failed": "<state>" }` | the command ended with any other status, a timeout included |
| `{ "when": <condition>, "go": "<state>" }` | the condition holds |
| `{ "after": "30m", "go": "<state>" }` | the record has been in the state that long |
| `{ "otherwise": "<state>" }` | always |

A condition is built from `field`, `query`, `eq`, `ne`, `lt`, `le`, `gt`,
`ge`, `all`, `any` and `not`.

A record with no way out open after its command ends is gone, and the
host says so in one line.

A way out may have `"event": { "name": "answered", "fields": ["usage"] }`:
the move that takes it says `name` as `data.event`, and carries those
fields too.

## Checking and drawing a weave

`stol` says what a weave does, and touches no clock and no network doing
it:

- `stol check <weave>` prints every fault, `file:line:column: message`,
  then each warning. `--json` prints them as data; `--host <threading>`
  also says each command the host would not find.
- `stol graph <weave>` draws every state and every way out, as Mermaid, or
  with `--format dot` or `--format svg`.
- `stol lsp` is a language server: an editor gets the faults as a weave is
  typed, goes to a state, renames one, and shows on hover what it does.

[`schema/`](../schema) holds a JSON Schema for a weave and for a
threading, and [`cue/`](../cue) the CUE they are made from.

## A weave runs commands

A weave can run commands, and a host runs every weave the same way,
wherever it came from. Do not run a weave you do not trust.
