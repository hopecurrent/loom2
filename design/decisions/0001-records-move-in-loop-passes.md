# 0001 — Records move in loop passes

Date: 2026-12-08. Decided by the owner. Settles plan item 12.5.

## Decision

A loom moves its records in passes of the loop (`LOOM-loop`), on a tick. It does
not move them inside the request that delivers them.

`POST /records` walks the gate, stores the envelope, and answers. It may ask for
a pass to run soon. It does not walk the record through the table.

## Why

A record's life is longer than a request. A lease times out; an upstream is
polled; work is done somewhere else and reported later. On a Cloudflare Worker,
or any host that lives only as long as a request, nothing can wait inside one.
The loop is also where effects are applied and where an upstream's record is
re-verified, and no host called it.

## What it replaces

`weave.rs` walked a record through the whole table inside the POST
(`drive_dev`, `drive_ci`), and set the ci results to `true` by hand.

## Consequences

- A poll straight after a POST may see the record before it has moved.
- The host owns the tick: an interval in `loom-server`, an alarm in a Durable
  Object.
- Plan items 12.6 to 12.9.
