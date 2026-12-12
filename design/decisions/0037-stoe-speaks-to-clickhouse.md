# 0037 — Stoe speaks to ClickHouse

Date: 2026-12-11. Decided by the owner. Adds to decisions 0025, 0026 and
0031, which stand.

## Context

Stoe's events go to ClickHouse (decision 0025, point 3), and `sto dash`
reads a sto's history from there (decision 0026). What a ClickHouse needs
to take them was written twice: the table and its migrations in
`adapters/` here, and again in `hopecurrent/infra`'s
`clickhouse-cloud/setup`, which also held the table's name, the user
that writes and its grant, the query of the address events are posted
to, the oldest ClickHouse that will do, and a sketch, `intended`, that
reads a weave beside its events. Moving that half here makes this
repository say, in a script of its own, that Stoe speaks to ClickHouse.

clickhouse-loom (ClickHouse/loom, a memory server many weaves share;
decision 0031) is named in this repository's decisions already, and the
design loop weave's commands reach it.

The owner, 2026-12-11 (issue #269):

- "so that's making the statement, stoe speaks to clickhouse. fine by me.
  clickhouse-loom too, sure."

Then, asked what a step that proved the setup on the service followed
(nothing: it was made up for the issue), the owner asked that the adapter
follow common practice as far as it can. Issue #269's comment "The brief,
changed (2026-12-11)" says what that changes.

## Decision

1. **Stoe speaks to ClickHouse.** Its ClickHouse adapter, the script that
   sets a ClickHouse up for it, and `sto dash` reading a sto's history
   from ClickHouse are Stoe's own, and live in this repository.

2. **Stoe may name clickhouse-loom** in its examples and guides.

3. **The adapter follows common practice as far as it can.**

## Proposed, for the briefs to settle

How it is built is not the owner's words. Proposed, from the changed
brief, and built by plan item 30.1:

- **`adapters/clickhouse/setup`** makes a ClickHouse ready for Stoe's
  events. It is told the ClickHouse by `CLICKHOUSE_ENDPOINT` and
  `CLICKHOUSE_ADMIN_KEY`, in the environment, and does one thing for each
  subcommand: `table`, `users`, `credentials writer|reader`, `address`,
  `intended <weave> <source>`. It needs Docker and curl only.
- **It knows nothing of where the ClickHouse runs.** ClickHouse Cloud's
  API, Fly.io and Cloudflare stay in `hopecurrent/infra`, which finds or
  makes the service, calls this script, and puts what `credentials` and
  `address` write straight into a host's secrets.
- **The proof is a test**, against a throwaway ClickHouse in Docker, run
  by `./check` and the pipeline. Nothing the script does to a service
  posts a made-up event.
- **Three identities, each with the least it needs.** `default` changes
  the schema and the users; a writer may insert into `stoe_events` and
  nothing else; a reader may select from it and nothing else, and is what
  `sto dash` and any check of a live service use.
- **A new key never locks out a running host.** Each role has two users,
  alternated; a new password goes to the one not in use, which then is the
  one in use. Which is in use is kept in the database. The threading names
  the user as it names the key, `{ "env": "CLICKHOUSE_USER" }`.
- **No password over a plain connection**: `http://` only to `localhost`,
  `127.0.0.1` and `[::1]`.
- **No secret is printed but by `credentials`**, and none is written to a
  file or passed as an argument of a program. The endpoint is said only by
  `address` (decision 0031).

## What it supersedes, and what it leaves standing

Nothing is superseded. "Not here" in `roadmap/stol.md` lists "a database
adapter": an adapter is still a command or an address (decision 0025,
point 2), and ClickHouse is reached as an address.

## Consequences

- Plan item 30.1: `adapters/clickhouse/setup` and its test.
- `hopecurrent/infra`'s `clickhouse-cloud/setup` keeps the Cloud API,
  Fly.io and Cloudflare, and calls this script for the rest.
- `sto dash` asks ClickHouse with the adapter's headers, which are a
  writer's: it is to read as a reader (finding 134).
