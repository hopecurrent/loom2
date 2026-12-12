# Adapters

An adapter is told each event it hears: a command handed the event on
its stdin, or an address the event is posted to (decision 0025, point 2).
A threading lists them under `adapters`, each with what it `hears`
(decision 0046):

| in `hears` | what the adapter is told |
|---|---|
| `"trace"` | the six events the stol says of a record |
| `"stol.record.moved"` | that one of the six, by its type |
| `"answered"` | `stol.record.said`, each time a way out of the weave says `answered` |

`hears` is required. A stol does not start with an adapter that hears
nothing, or that hears a name no way out of its weave says; `stol check
--host` says both, and warns of a name said that no adapter hears. Each event is a CloudEvent,
version 1.0, as JSON; `adapters/examples.jsonl` holds one of each of the
six types, then four that carry fields of their record (decision 0039).

| file | what it is |
|---|---|
| `append-to-file` | a command: appends each event as one line of a file |
| `clickhouse/migrations/` | the table `stol_events`, for the address below, and `stol_users_in_use`, as the changes that make them, in order |
| `clickhouse/schema.sql` | what those changes leave in the database, written by dbmate, never by hand |
| `clickhouse/setup` | makes a ClickHouse ready for the events: the table, the users that write and read, their keys, and the address |
| `examples.jsonl` | twelve example events: one of each of the six, then six that carry fields of their record, two of them what a way out said |

## A file

```json
"adapters": [ { "command": "adapters/append-to-file", "hears": ["trace"] } ]
```

The file is `events.jsonl` in the directory the host runs in, or the one
`STOL_EVENTS_FILE` names. It is JSON Lines: `jq`, `grep`, and the
ClickHouse insert below read it as it is, so a file kept on a laptop can be
loaded into ClickHouse later with one `curl --data-binary @events.jsonl`.

## ClickHouse Cloud

### Setting a ClickHouse up

`clickhouse/setup` does what the sections below say, one step a
subcommand (decision 0037). It needs Docker and curl and nothing else:
jq and dbmate run from their images. It is told the ClickHouse in the
environment, never as an argument:

| variable | what it holds |
|---|---|
| `CLICKHOUSE_ENDPOINT` | `https://host:8443`. `http://` is taken only for `localhost`, `127.0.0.1` and `[::1]`: a password is never sent over a plain connection to another machine |
| `CLICKHOUSE_ADMIN_KEY` | the password of `default` |

Three identities, each with the least it needs: `default` changes the
table and the users; a writer may insert into `stol_events` and nothing
else, and is what a host posts as; a reader may select from
`stol_events` and nothing else, and is what `stol dash` and any check of a
live service read as. Each role has two users, `stol_writer_a` and
`stol_writer_b`, `stol_reader_a` and `stol_reader_b`, so that a new
password never locks out a host still using the one before.

| subcommand | what it does | stdout |
|---|---|---|
| `table` | refuses a ClickHouse older than 25.3; applies the migrations dbmate has not; stops when the database is not what `schema.sql` says | one line, that it is |
| `users` | the two writers and the two readers exist, each with a password no one is told and exactly its one grant. A grant beyond it is revoked; a role granted to one stops the script | their grants |
| `credentials writer` or `credentials reader` | gives the user of the pair not in use a new password, and that user is then the one in use. The other keeps the password it has until the next time | two lines and nothing else: the user's name, then its password |
| `address` | asks nothing of ClickHouse; needs only `CLICKHOUSE_ENDPOINT` | the address events are posted to, one line, nothing else |
| `intended <weave> <source>` | a sketch: each move the weave intends, held, never seen or broken, by the events of `<source>`, which is sent as a query parameter | two tables |

Which user of a pair is in use is kept in the database, in the table
`stol_users_in_use` (a migration): one row each time `credentials` gives
a password, the newest row of a role naming its user. Only `default`
reads or writes it; it holds names, never a password.

What it is doing goes to stderr. It says the endpoint only in `address`,
a password only in `credentials`, and writes neither to a file nor into
an argument of a program: curl reads the user and key from a pipe, dbmate
from its environment. For a new ClickHouse:

```sh
export CLICKHOUSE_ENDPOINT=…  CLICKHOUSE_ADMIN_KEY=…   # from where they are kept
adapters/clickhouse/setup table
adapters/clickhouse/setup users
adapters/clickhouse/setup credentials writer   # into the host's CLICKHOUSE_USER and CLICKHOUSE_KEY
adapters/clickhouse/setup address              # into the host's CLICKHOUSE_URL
adapters/clickhouse/setup credentials reader   # into stol dash's CLICKHOUSE_READER_USER and CLICKHOUSE_READER_KEY, or a check's
```

`table` and `users` may be run again at any time and change nothing that
is right. To give a host a new key, run `credentials writer` again and
hand the host both lines; the user it holds now keeps working until the
`credentials writer` after that one. Pipe what `credentials` writes
straight to where it is read, a Worker's or a Fly.io app's secrets, never
a terminal; `hopecurrent/infra` does this for hopecurrent's own service.

The proof is a test, not a step run on a service:
`crates/server/tests/clickhouse.rs` starts a ClickHouse in Docker, runs
`table`, `users`, `credentials` and `address`, posts every event of
`examples.jsonl` as a writer, reads each back as a reader with each field
in its column and what the record carried whole, sums a carried number by
a carried name, and shows the writer may not read, the reader may not
write, and a new key leaves the user in use working. `./check` runs it,
here and in the pipeline.

### The table

`clickhouse/migrations/` is what the table is: each file is one change, in
the order of its name, and a file that is on main is never changed. What
comes next is a new file. [dbmate](https://github.com/amacneil/dbmate)
applies the files the database has not seen and records each in the table
`schema_migrations`:

```sh
DATABASE_URL='clickhouse+https://USER:PASSWORD@HOST:8443/default' \
  docker run --rm -e DATABASE_URL -v "$PWD/adapters/clickhouse:/db" \
  ghcr.io/amacneil/dbmate:2.39.0 --no-dump-schema up
```

`clickhouse/schema.sql` is what the files leave behind, as ClickHouse says
it. After a new migration, write it again with `dbmate dump` against a
database the files were applied to, and commit both. A database made in the
SQL console by running `schema.sql` whole is one dbmate takes as up to date.

ClickHouse does not undo a change that failed halfway: keep each migration
to one statement.

### The threading

Then, in the threading:

```json
"adapters": [
  {
    "url": { "env": "CLICKHOUSE_URL" },
    "headers": {
      "X-ClickHouse-User": { "env": "CLICKHOUSE_USER" },
      "X-ClickHouse-Key": { "env": "CLICKHOUSE_KEY" }
    },
    "hears": ["trace"]
  }
]
```

Add to `hears` each name your weave says that you want in the table, as
`"hears": ["trace", "answered"]`.

`CLICKHOUSE_URL` holds the address events are posted to, your service's
host name in place of `abc123.eu-west-1.aws.clickhouse.cloud`:

```text
https://abc123.eu-west-1.aws.clickhouse.cloud:8443/?query=INSERT%20INTO%20stol_events%20FORMAT%20JSONEachRow&async_insert=1&wait_for_async_insert=1&date_time_input_format=best_effort&input_format_skip_unknown_fields=1
```

`CLICKHOUSE_USER` and `CLICKHOUSE_KEY` hold the writer's name and
password, the two lines `setup credentials writer` writes: the name is
not fixed, as a new key goes to the other user of the pair. The address
is held as the key is (decision 0031): each is set where the host runs, on a laptop in
its environment and on a Worker as a secret, and neither is written in the
threading or in this repository. A host never says the address: where it
names the adapter, in a refusal to start, in a line for a post that
failed, or in `stol dash`, it says `$CLICKHOUSE_URL`. An address written
out in the threading, `"url": "https://…"`, still works, and is said up to
its query, as before. A variable named and not set stops the start, and
the host says which.
Each writer is given only what it needs, as `setup users` gives it:

```sql
GRANT INSERT ON default.stol_events TO stol_writer_a;
```

### Reading it back: `stol dash`

`stol dash` shows a stol's newest events from ClickHouse at the adapter's
address, its scheme, host and port only. It reads as a reader, never with
the adapter's headers, which are a writer's and may not read. The reader
is held in two variables where `stol dash` runs, the two lines
`setup credentials reader` writes:

| variable | what it holds |
|---|---|
| `CLICKHOUSE_READER_USER` | the reader's name, `stol_reader_a` or `stol_reader_b` |
| `CLICKHOUSE_READER_KEY` | its password |

They are sent as `setup` sends a user and a key, in `X-ClickHouse-User`
and `X-ClickHouse-Key`. When either is not set, the stol's ClickHouse
history says which, by name, and the rest of the page is as ever. Neither
the address, the key nor a header reaches the page.

Each event is one HTTPS `POST` to that address, with the event as its body.
ClickHouse answers 200 when the row is written, and 400 or 500 with the
reason in the body when it is not; nothing of a refused event is written.

What each part of the address in `CLICKHOUSE_URL` does, from
ClickHouse's documentation of its
[HTTP interface](https://clickhouse.com/docs/interfaces/http) and the
settings as `system.settings` describes them:

| part | why |
|---|---|
| `:8443` | ClickHouse's HTTPS port |
| `query=INSERT INTO stol_events FORMAT JSONEachRow` | "write the beginning of the query in the URL parameter, and use POST to pass the data to insert". `JSONEachRow` reads one JSON object as one row, by its keys |
| `async_insert=1&wait_for_async_insert=1` | one event is one tiny insert. ClickHouse advises against many small synchronous inserts (each makes a part on disk); an asynchronous insert is buffered with the others, and `wait_for_async_insert=1` answers only when the row is on disk, so a 200 still means written |
| `date_time_input_format=best_effort` | reads the event's `time`, RFC 3339 with or without fractions or an offset, into `DateTime64(3, 'UTC')` |
| `input_format_skip_unknown_fields=1` | a CloudEvent attribute the table has no column for (`datacontenttype`, an extension) is skipped, not refused |

Any URL parameter of ClickHouse's HTTP interface is a setting for that one
query, so these four hold whatever the service's own defaults are. A
recent server already defaults to all four; they are written out so that
an older one, or a changed profile, takes the same events.

### Where `data` goes

`data` is kept whole in one column of the `JSON` type, and its eight
fields are declared in that column with their types: `from`, `to`,
`reason`, `message`, `command`, `exit`, `stderr`, `duration_ms`. ClickHouse
stores each declared path as its own column, so `data.exit` is a
`Nullable(Int32)` column, read and filtered like any other, and a field an
event does not carry is `NULL`. A field no one declared yet is kept too,
as a dynamic path. Chosen over the two others:

- **Columns of their own, `data` dropped** (a `Tuple`, or ten top-level
  columns filled by `MATERIALIZED` expressions): a field stol adds later
  is lost until the table is changed.
- **`data` as a `String`, with materialized columns beside it**: every
  field is stored twice, `stderr` (up to 8 KB an event) the dearest.

The price: `data` read whole shows the declared fields an event did not
carry as `null`. It needs ClickHouse 25.3 or later, where the `JSON` type is
production ready; ClickHouse Cloud is.

```sql
SELECT time, subject, data.from, data.to, data.reason
FROM stol_events
WHERE source = 'issues' AND type = 'stol.record.moved'
ORDER BY time;

SELECT data.command, count(), avg(data.duration_ms), countIf(data.exit != 0)
FROM stol_events
WHERE type = 'stol.command.ended'
GROUP BY data.command;
```

### What a weave names

A weave may name fields of its records under `says` (decisions 0039 and
0046). An event of the trace carries those `says.trace` names that the
record has in `data.record`; a way out that says a name is said as its
own event, `stol.record.said`, with the name in `data.say` and the fields
`says` defines for it in `data.record`; and an event whose named fields
were past 16 KiB says `data.record_cut` in place of `record`. The table takes them as it is, with no migration: each is a
dynamic path of `data`, read as `data.record.<field>`. A path that holds
values of more than one type is read with a type named, as `::String`:

```sql
-- What the model calls of each model took in, from weaves that put the
-- model and its usage in the record and say them on a way out:
-- "says": { "answered": ["model", "usage"] }.
SELECT data.record.model::String AS model,
       sum(data.record.usage.in::UInt64) AS tokens_in,
       count() AS answers
FROM stol_events
WHERE type = 'stol.record.said' AND data.say = 'answered'
GROUP BY model
ORDER BY model;
```

`data.^record` reads the record's fields as one object. A store with
fixed columns would map the three keys in its own folder here.

An event sent twice (a retry after a lost answer) may be dropped as a
repeated insert, where the table keeps a deduplication log as ClickHouse
Cloud's do, or kept as a second row with the same `id`. Count with
`uniqExact(id)`, or read with `LIMIT 1 BY id`, where that matters.

## Proved against ClickHouse in Docker

On 2026-12-10, `clickhouse/clickhouse-server:latest` (26.11.16.15,
linux/arm64), over plain HTTP on a local port in place of Cloud's HTTPS,
with a local password in place of the key. Each event of
`examples.jsonl` was posted alone, as an address adapter posts it:

```sh
URL='http://localhost:18123/?query=INSERT%20INTO%20stol_events%20FORMAT%20JSONEachRow&async_insert=1&wait_for_async_insert=1&date_time_input_format=best_effort&input_format_skip_unknown_fields=1'
while IFS= read -r event; do
  printf '%s' "$event" | curl -sS -w 'HTTP %{http_code}\n' -X POST \
    -H 'Content-Type: application/cloudevents+json' \
    -H 'X-ClickHouse-User: default' -H "X-ClickHouse-Key: $CLICKHOUSE_KEY" \
    "$URL" --data-binary @-
done < adapters/examples.jsonl
```

Each answered `HTTP 200`, and the rows read back with every field in its
column (the 23.11 brief records the output). A pretty-printed event with an
extra attribute and an undeclared `data` field was taken too, its
nanoseconds cut to milliseconds; an event whose `time` was not a time was
answered `HTTP 400` with `CANNOT_PARSE_DATETIME`, and no row was written.
A user then called `stol_writer`, granted only `INSERT`, could insert (200) and
not read (403, `ACCESS_DENIED`). The six lines of `examples.jsonl` sent in
one `POST` became six rows.

That proof is now `crates/server/tests/clickhouse.rs`, run by `./check`
("Setting a ClickHouse up").

Not proved here: ClickHouse Cloud itself, and HTTPS. The URL and headers
are the ones its documentation gives for port 8443.
