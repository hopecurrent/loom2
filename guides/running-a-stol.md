# Running a stol

A stol is started from a weave's file, `stol <weave>`, or from a threading,
`stol --host <threading>`. This guide says what a threading holds, what a
stol serves, how it fails, and where it runs.
[Weavecode](weavecode.md) says what a weave holds.

## A threading

A threading is everything a host is told, as data: how one weave is
deployed in one place. This is [`examples/dev.json`](../examples/dev.json),
the threading of
[`examples/weaves/dev.stol.json`](../examples/weaves/dev.stol.json):

```json
{
  "weave": "weaves/dev.stol.json",
  "port": 3000,
  "data": "dev.journal",
  "leaves": {
    "work": { "command": "scripts/work", "limit": "10m" },
    "check": { "command": "scripts/check", "limit": "10m" }
  }
}
```

| key | what it says |
|---|---|
| `weave` | the weave's file, found from the threading's folder |
| `port` | the port; 3000 when no one says |
| `listen` | the address; `127.0.0.1` when no one says |
| `data` | the file the records are kept in, so a restart loses none; memory when no one says |
| `leaves` | each command by name: what runs, and its time limit (thirty minutes when none is written) |
| `token` | the variable holding the one shared token, `{ "env": "STOL_TOKEN" }`; every request but `GET /health` then needs `Authorization: Bearer <token>` |
| `adapters` | who is told the events: a command, or an address, each with what it `hears`: `"trace"` for the six, one of their types, or a name the weave says ([`adapters/`](../adapters)) |
| `log_keep` | how much of a command's stderr a record's log keeps; 8 KB when no one says |
| `image` | the weave's image: on a laptop each command runs in a new container of it |
| `variables` | the variables a laptop hands that container |

A key the threading does not know is an error, and the host says every
key it knows. The flags `--weave`, `--port`, `--listen`, `--data` and
`--run <name>=<command>` each say one of these, and a flag given beside
`--host` stands over the file.

### Where a command is found

The host finds a command in this order: the threading's `leaves`, then
the file named for it in a `leaves` folder beside the weave. The
machine's command path is never searched. A host with no command for a
state that runs one does not start, and says where it looked.

### Who can reach it

A host listens on `127.0.0.1` unless it is told another address: anyone
who can reach the port can post a record, and so have a command run.
`--listen 0.0.0.0` listens on every interface.

## What a stol serves

| request | what it does |
|---|---|
| `POST /records` | holds the body as a record; `?state=<state>` names where |
| `GET /records` | every record held, each `{"id","state","since","record"}` |
| `GET /records?state=<state>` | only the records in that state |
| `GET /records/{id}` | one record, with its log |
| `PATCH /records/{id}` | changes fields of the record, never its state; replies with the record |
| `DELETE /records/{id}` | the record is no longer held |
| `GET /weave` | the weave this stol runs, as it was handed it |
| `GET /health` | running, the build, the weavecode version, the weave's name and SHA-256; needs no token |
| `GET /.well-known/stol.json` | the manifest |

The body of a post is the record itself, any JSON object.
`Idempotency-Key` is the post's own ID, a string in double quotes: the
same key sent again is answered as the first time, and no second record
is held. With no key, every post is a new record.

The body of a patch is a JSON object, laid over the record as a JSON
Merge Patch (RFC 7396): a field given is set, a field given as `null` is
removed. A patch cannot name a state. After it the stol tries the ways
out of the record's state again, so a record that waits in a state with
no command moves when a `when` now holds:

```bash
curl -X PATCH localhost:3000/records/1 -H 'content-type: application/json' \
  -d '{"answer":"ship it"}'
curl -X DELETE localhost:3000/records/1
```

A patch is refused with 409 while the command of the record's state is
running: the command was handed the record as it was. A delete is not:
the record is gone at once, the command is killed (a Worker runs
none), and its ending moves nothing. A delete is said as the event `gone`, with
the reason `Deleted`. `PUT` is not served.

Six events, as CloudEvents, go to the adapters that hear `trace` or
their type: a record posted, refused, moved or gone, and a command
started or ended. What a way out says goes, as `stol.record.said`, to the
adapters that hear its name. Each carries the fields of its record that
the weave names, up to 16 KiB. An adapter that fails stops nothing; a
stol does not start with an adapter that hears nothing, or hears a name
its weave never says, and `stol check --host` says both.

`stol dash <threading>…` serves one page on `127.0.0.1:3001` that shows
each stol's health, its drawing with the records in each state, a record's
log, and what happened. It reads ClickHouse as the reader
`CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY` hold
([`adapters/README.md`](../adapters/README.md)).

## When a stol fails

Three things can fail, and each gets its own reply. **Input** goes back
to the caller: the record is not held, and the reply says why. A
**local** failure (the store) fails the step, and no move is kept. A
**construction** failure stops the process: a stol either starts valid, or
does not start, and it says every fault it found.

Nothing fails quietly. There is no fourth result that means "nothing
happened".

## Where a stol runs

A weave runs in each of these places; what differs is the threading. A
Cloudflare Worker is like a web page: it makes requests and runs no
command (decision 0045), so it runs only a weave whose every state's leaf
is a request. A weave with a state that runs a command does not start
there: the Worker, `scripts/deploy` and `stol check --host` (for a
threading with a `wrangler.jsonc` beside it) each refuse it, naming every
such state. No leaf is a request until plan item 29.1 is built, so today
a Worker runs a weave with no command.

| place | how far it was proved |
|---|---|
| a laptop, the `stol` binary | `./check` on every commit; the examples by hand |
| a laptop, each command in the weave's image | by test, and once with real Docker |
| Fly.io: the host inside the weave's image | the image run locally the way Fly.io would (`scripts/test-fly-image`); no real deploy |
| a Cloudflare Worker: one Durable Object, no command | the host by test, natively; never on Cloudflare |

`scripts/deploy <directory> fly|cloudflare` deploys a weave's directory
and asks the place's `GET /health` until it serves that weave; it has made
dry runs only. [`design/hosts.md`](../design/hosts.md) sets the places
side by side, [the issues example](../examples/issues/README.md) runs one
weave with its command in a container and on Fly.io, and
[`crates/worker/wrangler.jsonc`](../crates/worker/wrangler.jsonc) is a
Worker's configuration.

A store saved before 2026-12-10 is not read: remove the journal file named
by `data`, and on a Worker the object's storage, before upgrading.
