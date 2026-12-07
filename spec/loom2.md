# Loom2 Specification

Version 0.2.0

Loom2 is a mechanical gate framework. A loom instance consumes records of one
or more types, checks them against a gate, and produces records that become
input for other looms. Multiple instances form a directed graph. Each loom runs
the same engine; each domain is a table and a strategy. Looms communicate over
HTTP using a shared envelope format.

## 1. A loom instance

Three things, and only three, define a loom instance:

| attribute | what it is | example (dev loom) |
|---|---|---|
| **Input** | The record types this loom consumes | `["work-item"]` |
| **Gate** | The condition that must be true for a transition to pass | Named tests go from red to green; only `src/` changed |
| **Canon** | The record types this loom produces — what it proves | `["candidate"]` |

Input and canon are the manifest's `consumes` and `produces` arrays. The gate
is the transition table. A boundary state in the DFA corresponds to a produced
record type. When a record reaches a boundary state, it is wrapped in an
envelope and served to downstream looms.

## 2. The three pieces

| piece | role | question | pure? |
|---|---|---|---|
| `walk(table, record, event, params)` | **Rules** | Is this move legal? | pure |
| `decide(view, now)` | **Strategy** | What moves should I try? | pure |
| `adapter.apply(name, params)` | **Mechanism** | Make it durable. | dirty (IO) |

The loop calls them in sequence:

1. **Build view** — adapter reads → snapshot of the world
2. **Decide** — `decide(view, now)` → events ("try these moves")
3. **Walk + apply** — `walk()` checks each move; adapter executes the effects

## 3. Transition tables

A DFA is one `const` array of transition rows. One `walk()` interpreter
consumes the table. The table is data; `walk()` is generic and ~30 lines.

```typescript
interface Transition<R extends { state: string }, P = unknown> {
  from: string;            // state name, or '*' for catch-all
  event: string;           // event name, or '*' for catch-all
  guard?: Guard<R, P>;     // pure predicate, undefined → pass
  to: string | undefined;  // undefined → refuse
  effects?: string[];      // effect names for the adapter
  recovery?: boolean;      // true → retry/recovery path
}
```

`walk()` scans the table in array order. The first row whose `from` matches
the record's state (exact or `'*'`) AND whose `event` matches the given event
(exact or `'*'`) is used. `'*'` rows must appear after all concrete rows.

Guards are pure: `(record, params) => string | undefined`. Returns `undefined`
to pass; returns a string to refuse with that reason.

### Inventing a table

1. **Name the states.** What are the natural stages? For a codebot: `queued → claimed → running → candidate → done`.
2. **Name the edges.** For each pair of states, name the event that crosses it: `claim`, `start`, `finish`, `accept`, `reject`.
3. **Name the failure paths.** What if the worker dies? (`timeout → lost`, `reclaim → queued`). What if CI rejects? (`reject → queued`). Half the table is recovery.
4. **Write guards for each edge.** Each guard is a question you'd ask a human reviewer. If you wouldn't bother a human with it, don't write a guard.

## 4. Adapter

The adapter is the IO boundary. One write method, domain-specific read methods.

```typescript
interface Adapter {
  apply(name: string, params: unknown): Promise<string | undefined>;
  // Read methods are domain-specific and declared by each domain's adapter.
}
```

Effects are string names: `'write_item'`, `'ingest_envelope'`, `'log_transition'`.
The DFA emits effect names; the adapter resolves them. No dependency injection,
no interfaces, no wiring function.

The adapter is responsible for three stores:

| store | what it holds | behavior |
|---|---|---|
| **Domain records** | One row per record this loom knows about, with current `state` | Updated in place on `write_item` |
| **Event log** | One row per transition applied | Append-only: `{ recordId, event, from, to, at, guardResult, effects }` |
| **Envelopes** | Boundary-state records, wrapped for downstream consumption | Computed from domain records, not stored separately |

The event log is the primitive you cannot reconstruct from snapshots. Without
it, you cannot answer "was this record ever in state X?" or "why was it
rejected?".

Envelopes are computed from domain records: `GET /records/:type` scans domain
records for `state === boundary_state_for(type)` and wraps the matching ones
as envelopes. No second store, no sync problem.

## 5. Boundary states

A **boundary state** is a DFA state that maps to a produced record type. The
manifest's `produces` array declares the types. A loom reaches a boundary state
when `walk()` transitions a record to that state.

Example for the dev loom:
- State `candidate` → envelope type `"candidate"` → consumed by CI loom
- State `queued` is not a boundary state — it's entry, not exit

Boundary states are the only states visible to other looms. Everything between
entry and exit is the loom's own business. Internal states like `leased`,
`running`, `lost` are never published.

## 6. Domain

One domain = one table + one `decide` function + one adapter.

```typescript
interface Domain {
  name: string;
  table: Transition[];
  adapter: Adapter;
  decide: (view: any, now: number) => Event[];
  buildView: (adapter: Adapter) => Promise<any>;
  /** Which DFA states map to which produced envelope types. */
  boundaryStates: Record<string, string>; // state → type, e.g. { candidate: 'candidate' }
}
```

`decide` is pure strategy. It reads the view snapshot and returns events. Same
view + same `now` = same events. No clock, no IO, no mutation.

## 7. Main loop

The main loop is generic — the same for every domain:

```
1. Poll upstreams for new records → ingest into domain store
2. Build view (adapter reads → snapshot)
3. decide(view, now) → events
4. For each event: walk(table, record, event, params) → effects
5. For each effect: adapter.apply(effect, params)
6. For each record that reached a boundary state: compute envelope (no separate store)
```

No named "tick" component. No lock in the core. These are deployment concerns.

## 8. The Envelope (wire format)

Every record that moves between looms is wrapped in an envelope. This is the
inter-loom protocol. The envelope is JSON.

```typescript
interface Envelope<R = unknown> {
  id: string;            // unique record ID (UUID or similar)
  type: string;          // record type for routing: "work-item", "candidate", "finding"
  schemaVersion: number; // for schema evolution (current: 1)
  producedBy: string;    // loom ID that produced it, e.g. "dev-loom::dawn-macbook"
  producedAt: number;    // Unix milliseconds — cursor for polling
  dependsOn: string[];   // envelope IDs this record depends on (for invalidation chains)
  record: R;             // domain payload — only looms that understand this type read it
}
```

Envelopes are computed on request (`GET /records/:type?since=<ts>`) from the
domain records. They are not stored in a separate table. The computation is:
filter domain records where `state === boundary_state_for(type)` and
`lastTransitionAt > since`, wrap in an envelope.

## 9. The Manifest (discovery)

Every loom serves its manifest at `/.well-known/loom.json`.

```typescript
interface LoomManifest {
  name: string;           // e.g. "dev-loom"
  id: string;             // unique instance ID, e.g. "dev-loom::dawn-macbook"
  consumes: string[];     // record types this loom reads
  produces: string[];     // record types this loom writes
  gate: string;           // human-readable description of the gate
  endpoint: string;       // URL where this loom is reachable
  publicKey?: string;     // for future signature verification
}
```

Each entry in `produces` maps to a boundary state in the DFA. Each entry in
`consumes` maps to a record type the loom polls from upstream.

## 10. HTTP API

Each loom serves three endpoints:

### GET /.well-known/loom.json

Returns the manifest. Used for discovery and graph visualization.

### GET /records/:type?since=<timestamp>

Returns envelopes of the given type produced after the given timestamp.
Computed from domain records — not a separate store. The `since` parameter
is a Unix millisecond timestamp.

Response: `200 OK` with `Envelope[]` body.

### POST /records

Submit an envelope to this loom. The loom ingests it into its domain records
(idempotent — same ID is not ingested twice) and processes it on the next
main loop pass.

Request body: `Envelope`
Response: `201 Created` with `{ id: string }`

## 11. The weave

Looms form a directed graph. Edges are record type matches. A loom declares
what it consumes and produces in its manifest. The graph emerges from the set
of manifests.

No central orchestrator. No pipeline config. Adding a loom to the weave:
deploy it, add its URL to downstream looms' upstream configs. Removing one:
remove the URL.

Each loom polls upstream for what it consumes, and serves HTTP for downstream
looms to poll from it. No push, no webhooks, no central message bus. Each
loom pulls from whoever has what it needs.

Cycles are normal: review loops back to design, retrospective feeds design,
CI rejection feeds back to dev. Every node re-verifies; cycles are bounded by
the gate at each node.

### The human is not a loom

The owner writes design briefs, accepts specs, files bug reports. They are the
only source of intent. Every loom is a mechanical gate on that intent —
verifying, refining, proving — but the intent comes from outside the system.

## 12. Trust model

Every loom re-verifies. The envelope carries the claim; the downstream loom
checks it. No loom trusts upstream.

For v1, looms communicate over HTTPS or a shared tailnet (Tailscale,
WireGuard). Trust comes from the network. Cryptographic signatures on
envelopes are a v2 concern.

## 13. Durability

The HTTP adapter is stateless between requests. Records live in a durable
adapter backing — SQLite, a Durable Object, a spreadsheet, git. The envelope
metadata (`dependsOn`, `producedAt`) can chain into git commits for an
append-only, verifiable history. The HTTP polling endpoint is the live feed
(what happened recently); git is the permanent record (what was decided).

## 14. Adding a new loom

1. Create a directory: `domains/<name>/`
2. Define the record type and its states
3. Write the transition table
4. Write `decide(view, now) → Event[]`
5. Write the adapter (reads + `apply()` + event log)
6. Write `buildView(adapter) → View`
7. Declare `boundaryStates` — which states emit which envelope types
8. Export a `create<Name>Domain(): Domain` function
9. Write a manifest with `consumes` and `produces`

The core (`walk()`, main loop, envelope format, HTTP adapter) does not change.

## 15. Standard guard combinators

| combinator | signature | behavior |
|---|---|---|
| `none` | `Guard<any, any>` | Always passes |
| `all(...guards)` | `Guard[] → Guard` | Passes when all guards pass |
| `any(...guards)` | `Guard[] → Guard` | Passes when any guard passes |

Guards compose. They never read the clock, touch IO, or mutate.
