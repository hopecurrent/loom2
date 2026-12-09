# 0002 — A loom on a Worker is one Durable Object

Date: 2026-12-08. Decided by the owner. Settles plan item 13.3. Superseded in
part by decision 0013.

## Decision

On Cloudflare, one loom is one Durable Object. Its fetch handler is the spec's
HTTP surface (manifest, `POST /records`, `GET /records/{type}?since=`,
`GET /held/{type}`, and `POST /notify` for a notification, decision 0012). Its
SQLite storage is the store. Its alarm is the loop pass.

The loop pass is replaced by decision 0013, point 1: the alarm calls `step`.

The host is written in Rust and reuses `loom-core` and the engine, built for
WebAssembly.

## Why

A loom is one table, its own records, and its own clock. A Durable Object is
one single-threaded instance with its own storage and its own alarm. The alarm
gives the tick of decision 0001 with no process left running, and a loom with
nothing to do costs nothing.

## Consequences

- The engine must build for WebAssembly: plan item 13.2.
- The store and upstream traits must be usable from a host whose types are not
  `Send`.
- Plan items 13.5 to 13.8.
