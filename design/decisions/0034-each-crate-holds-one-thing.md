# 0034 — Each crate holds one thing

Date: 2026-12-11. Decided by the owner: of the briefs of plan section
27, "looks good", and asked whether to mark this decided, commit it and
start the first two items, "Yes, go ahead". Adds to decisions 0012, 0013 and 0026. Changes what brief 24.4
said of where the drawing is made.

## Decision

1. **The engine is the sto and nothing else.** `stoe-engine` holds a
   weave read (`define`), a sto built from it (`construct`), one record
   stepped (`record`), `step`, the store as the engine sees it (`store`)
   and the kinds of failure (`failure`). Nothing that only a host or only
   a tool calls is in it.

2. **The tools over a weave have a crate of their own, `stoe-tools`.**
   `check` and `graph` move there. It has no IO, as the engine has none,
   so the binary, the language server and the dashboard call it in their
   own process. It depends on the engine; the engine does not know it.

3. **What every host is told and says has a crate of its own,
   `stoe-host`.** The threading as it is read, the leaves, the token and
   the adapters (today `engine/src/host.rs`), what a host replies
   (`serve`) and the six events (`event`) move there. It has no IO. Both
   hosts depend on it. What `step` itself reads of these stays in the
   engine.

4. **The drawing is read from the weave alone.** A weave with faults is
   not drawn, and its faults are found in one place, the one `check`
   finds them in. The drawing builds no sto and makes up no name and no
   address.

5. **One name, one thing, among the files.** In `stoe-server`, `host.rs`
   reads a threading and is not the host: it is `threading.rs`. The host
   there is `sto.rs`, which decision 0033 named, and stays.

6. **What both hosts do alike is written once,** in `stoe-host`: the
   events a step makes, in their order, and the event a command's ending
   is said as.

7. **The binary stays in `stoe-server`,** and each command it has is a
   file of its own, as `lsp.rs` and `dash.rs` are. `main.rs` reads the
   command line and calls one.

## Why

The owner, 2026-12-11, of the code as it stood: "drawing the graph is in
the engine. feels accessory."

`crates/engine` holds three things. The sto. What both hosts share
(`host.rs`, `serve.rs`, `event.rs`, about 1,700 lines), there because it
has no IO and the engine was the one crate with none. And two tools
(`check.rs`, `graph.rs`, about 1,050 lines), which no host calls: only
`main.rs`, `lsp.rs` and `dash.rs` in `stoe-server` do. A Worker links
the engine and so carries both tools. The crate's own first line says "a
sto as one call, `step`".

The drawing builds a sto under a made-up name and address to find the
weave's faults, and `check` makes up another pair. The drawing then reads
each way out from the built sto's table and its condition from the weave,
and matches the two by a way out's place in its state.

## Not decided here

- **A crate for the binary alone.** It would leave `stoe-server` holding
  only the host. The tests that run the binary would move with it. Not
  taken: the cost is larger than the others together.
- **`sto.rs` and `host.rs`.** The laptop's host is `stoe_server::sto` and
  the Worker's is `stoe_worker::host`. Decision 0033 named the first.
- **`crates/worker/src/git.rs`.** It is a rule for what a container may
  ask of its git host, and it names the branches work is pushed to. It is
  finding 117, and the owner's to place.
- **Splitting `stoe-host`'s threading module** into the threading, the
  leaves and the token.

## Consequences

- The two new crates are `stoe-tools` and `stoe-host` (the owner,
  2026-12-11: "Use stoe-* now").
- 27.7 changes `main.rs`, as any item that adds a command does: whichever
  lands second rebases.
- `AGENTS.md`, "The parts", is rewritten by item 27.8.
