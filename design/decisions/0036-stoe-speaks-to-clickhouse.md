# 0036 — Stoe speaks to ClickHouse

Date: 2026-12-11. Decided by the owner. Adds to decisions 0025, 0026 and
0031, which stand.

## Context

Stoe's events go to ClickHouse (decision 0025, point 3), and `sto dash`
reads a sto's history from there (decision 0026). What a ClickHouse needs
to take them was written twice: the table and its migrations in
`adapters/` here, and again in `hopecurrent/infra`'s
`clickhouse-cloud/setup`, which also held the table's name, the user
`stoe_writer` and its grant, the query of the address events are posted
to, the oldest ClickHouse that will do, and a sketch, `intended`, that
reads a weave beside its events. Moving that half here makes this
repository say, in a script of its own, that Stoe speaks to ClickHouse.

clickhouse-loom (ClickHouse/loom, a memory server many weaves share;
decision 0031) is named in this repository's decisions already, and the
design loop weave's commands reach it.

The owner, 2026-12-11 (issue #269):

- "so that's making the statement, stoe speaks to clickhouse. fine by me.
  clickhouse-loom too, sure."

## Decision

1. **Stoe speaks to ClickHouse.** Its ClickHouse adapter, the script that
   sets a ClickHouse up for it, and `sto dash` reading a sto's history
   from ClickHouse are Stoe's own, and live in this repository.

2. **Stoe may name clickhouse-loom** in its examples and guides.

## Proposed, for the briefs to settle

How it is built is not the owner's words. Proposed, and built by plan
item 29.1:

- **`adapters/clickhouse/setup`** makes a ClickHouse ready for Stoe's
  events. It is told the ClickHouse by `CLICKHOUSE_ENDPOINT` and
  `CLICKHOUSE_ADMIN_KEY`, in the environment, and does one thing for each
  subcommand: `table`, `writer`, `key`, `address`, `prove`,
  `intended <weave> <source>`. It needs Docker and curl only.
- **It knows nothing of where the ClickHouse runs.** ClickHouse Cloud's
  API, Fly.io and Cloudflare stay in `hopecurrent/infra`, which finds or
  makes the service, calls this script, and puts what `key` and `address`
  write straight into a host's secrets.
- **`key` and `address` write one line, and nothing else, to stdout**, so
  that what reads them is handed the value alone. No secret is printed but
  by `key`, and none is written to a file or passed as an argument of a
  program. The endpoint is said only by `address` (decision 0031).

## What it supersedes, and what it leaves standing

Nothing is superseded. "Not here" in `roadmap/sto.md` lists "a database
adapter": an adapter is still a command or an address (decision 0025,
point 2), and ClickHouse is reached as an address.

## Consequences

- Plan item 29.1: `adapters/clickhouse/setup`.
- `hopecurrent/infra`'s `clickhouse-cloud/setup` keeps the Cloud API,
  Fly.io and Cloudflare, and calls this script for the rest.
