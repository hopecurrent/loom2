# 0005 — A weave may have a cycle

Date: 2026-12-08. Decided by the owner. Settles plan item 15.2.

## Decision

Looms may consume each other's records, directly or through others. A weave is
a graph, not only a chain.

## Why

The work a weave describes is often a loop: design and review, write and test,
plan and deliver and plan again. A weave that could not go round could not
describe them.

## Consequences

- A loom must start, and keep running, while an upstream is not there yet or
  has gone away. An upstream that does not answer is an upstream failure, as
  today, and never stops a loom being built.
- Nothing bounds how many times a record goes round. A table that needs a
  bound has a guard that counts.
- The spec says so in one line: plan item 14.3.
