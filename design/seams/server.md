# The server seam

**Question.** What does the IO layer own, and what must always be true of it?

**Answer.** Server depends on core and adds the IO layer: the main loop
(poll upstream, build view, decide, walk, apply effects), the axum adapter
(manifest, poll, submit), composition and discovery, and the domain loom
definitions. It is the only crate allowed to depend on axum, tokio, and
reqwest. Core owns matching and guards; server owns the clock, the socket,
and the effect calls.

**Status.** `crates/server/src/` currently contains only `lib.rs` and
`domains/mod.rs` (doc comments, no items). There is no `http.rs`,
`engine.rs`, or `wiring.rs`, and `cargo test -p loom-server` runs 0 tests.
Every invariant below is therefore an obligation on code that does not exist
yet; each check in [Checks](#checks) records whether it can run today.

## Invariants

1. **The route set is closed.** The adapter mounts exactly three surfaces:
   `GET /.well-known/loom.json`, `GET /records/:type`, `POST /records`. No
   catch-all handler serves records or the manifest. — [LOOM-http-manifest],
   [LOOM-http-poll], [LOOM-http-submit]

2. **The manifest is one value, held for the process lifetime.**
   `GET /.well-known/loom.json` serializes a `loom_core::LoomManifest` with
   `name`, `id`, `consumes`, `produces`, `gate`, `endpoint`. The same value
   that answers the GET is the value that decides which `:type` values the
   poll route serves. It is not rebuilt per request. —
   [LOOM-http-manifest], [LOOM-manifest], [test:
   `looms_manifest_serializes_all_fields`]

3. **Poll is a strict half-open filter.** `GET /records/:type?since=<ts>`
   returns exactly the envelopes with `envelope_type == type` and
   `produced_at > ts`. `produced_at == ts` is excluded; `produced_at < ts` is
   excluded; an envelope of another type is never included. —
   [LOOM-http-poll], [LOOM-envelope-poll]

4. **Envelopes leave in core wire shape.** The poll route serializes
   `loom_core::Envelope` values; the adapter does not hand-build JSON. The
   wire object carries `id`, `type`, `schemaVersion`, `producedBy`,
   `producedAt`, `dependsOn`, `record`, and `schemaVersion`/`record` are
   passed through unmodified. — [LOOM-envelope-fields], [test:
   `looms_envelope_round_trips_through_json`,
   `looms_envelope_uses_wire_field_names`]

5. **Submit is keyed by `id`.** `POST /records` stores an accepted envelope
   under `envelope.id`. Posting the same id again is a no-op: the stored
   envelope keeps its `produced_at` and its position in later polls. One id
   maps to one envelope. — [LOOM-http-submit]

6. **Only well-formed envelopes enter the store.** An accepted body
   deserializes as `loom_core::Envelope` with all seven fields present and a
   `type` in the manifest's `consumes`. Anything else is rejected and the
   store is unchanged. — [LOOM-http-submit], [LOOM-envelope-fields],
   [LOOM-manifest]

7. **One pass has one order.** A pass performs exactly: poll upstreams,
   build the view, call `decide(&view, now)`, then for each returned `Event`
   call `walk()`, then apply the effects of each `Allowed` result. No stage is
   skipped, reordered, or run twice within a pass. — [LOOM-loop]

8. **Effects follow the walk result, in declaration order.** `walk()` runs
   before any `apply()`. For `WalkResult::Allowed`, `apply()` is called once
   per name in `effects`, in that order, with no extra names. For
   `WalkResult::Refused`, `apply()` is not called and the record's state is
   unchanged. — [LOOM-effects], [test:
   `looms_effects_returned_in_declaration_order`]

9. **State moves only through an allowed walk.** The record's new state is
   `WalkResult::Allowed::new_state`, written via `Stateful::set_state`. No
   other write path sets a state; a `Refused` leaves `state()` unchanged. —
   [LOOM-walk], [LOOM-effects]

10. **The clock enters once per pass.** `decide` receives time only through
    its `now` argument, consistent with the pure-strategy definition of
    `decide`. Guards read no clock. The single clock read is the one that
    produces `now` at the top of a pass. — [LOOM-loop], [spec §1 `decide`]

11. **Discovery is a manifest read.** An upstream loom is learned by
    fetching its `/.well-known/loom.json` from its endpoint. There is no
    static table of all looms and no component that assigns work between
    them. — [LOOM-weave-no-orchestrator]

12. **Every received record is re-verified locally.** Any envelope the server
    acts on goes through this loom's own table and guards, regardless of
    `producedBy` or of the upstream's HTTP status. No upstream field bypasses
    `walk()`. — [LOOM-weave-reverify], [test: `looms_walk_first_match_wins`]

13. **The dependency boundary holds.** `loom-core` declares no `axum`,
    `tokio`, or `reqwest`; `loom-server` declares all three. — [check 8]

## Illegal states

1. **Manifest drift.** A manifest response that disagrees with the
   `consumes`/`produces` used by the poll and submit routes, or a manifest
   recomputed per request. One value, built at wiring time. —
   [LOOM-http-manifest], [LOOM-manifest]

2. **Two rows for one id.** A store holding two envelopes with the same
   `id`, or a re-post that moves an existing envelope's `produced_at`. —
   [LOOM-http-submit]

3. **A poll hole.** A stored envelope with `produced_at > since` missing from
   the response, or one with `produced_at <= since` present. —
   [LOOM-http-poll]

4. **Cross-type leak.** `GET /records/:type` returning an envelope whose
   `type` differs from `:type`, or serving a type absent from the manifest's
   `produces`. — [LOOM-http-poll], [LOOM-manifest]

5. **A partially formed envelope in the store.** An entry missing any of
   `id`, `type`, `schemaVersion`, `producedBy`, `producedAt`, `dependsOn`,
   `record`, or an entry whose `type` is outside `consumes`. —
   [LOOM-envelope-fields], [LOOM-http-submit], [LOOM-manifest]

6. **Effect without an allowed transition.** `apply()` called for a
   `Refused` walk, or called with a name absent from the matched row's
   `effects`, or called before `walk()`. — [LOOM-effects], [LOOM-walk]

7. **A state written outside a walk.** `set_state` called with anything other
   than `Allowed::new_state`, or called after `Refused`. — [LOOM-walk],
   [LOOM-effects]

8. **An orchestrator edge.** Any module that keeps a global set of looms,
   writes another loom's store, or assigns work to a loom. Discovery is an
   HTTP read of a manifest and nothing else. — [LOOM-weave-no-orchestrator]

9. **An inherited gate.** Any path that treats a record as valid because
   `producedBy` names a known loom, or because the upstream answered 2xx. —
   [LOOM-weave-reverify]

10. **A panic on IO.** `unwrap()`, `expect()`, or `panic!` on an HTTP, socket,
    or store result: the workspace lints deny all three, so these outcomes are
    values (a rejection or an error response), never process death. —
    [LOOM-http-submit], [LOOM-http-poll], [LOOM-loop]

## Failure classes

1. **Upstream poll fails** (connect error, timeout, non-2xx manifest or
   records response, or a body that does not parse as a manifest). The pass
   keeps the view it already has, applies no effects for records it did not
   receive, and the server stays up; the next pass re-polls. — [LOOM-loop],
   [LOOM-weave-no-orchestrator]

2. **Malformed submitted envelope.** A body that is not JSON, is missing a
   required field, or carries a `type` outside `consumes` is rejected and the
   store is unchanged. The spec fixes the rejection, not the status code. —
   [LOOM-http-submit], [LOOM-envelope-fields], [LOOM-manifest]

3. **Duplicate submitted id.** Not an error: the response succeeds and the
   store still holds exactly one envelope for that id. — [LOOM-http-submit]

4. **Refused transition.** `WalkResult::Refused { reason }` is a normal
   outcome: no effect runs, no state changes, and `reason` is available to the
   caller. A table with no matching row, and a matched row with `to: None`,
   both land here. — [LOOM-walk], [LOOM-guard], [test:
   `looms_walk_no_row_matches_refused`, `looms_guard_refuses_on_some`,
   `looms_walk_catch_all_refuses_when_no_concrete_match`]

5. **Effect application fails.** An `apply()` error stops that event's effect
   list at the failing effect, is reported to the pass, and does not mark the
   event applied. Later effects for that event do not run; earlier effects are
   not replayed within the same pass. — [LOOM-effects]

6. **`decide` names a record absent from the view.** That event is dropped
   without a `walk()` call and without effects; the remaining events in the
   pass still run. A missing record must not become a panic. — [LOOM-loop],
   [check 9]

7. **`since` in the future, or no stored records above it.** The poll returns
   an empty list, not an error and not all records. — [LOOM-http-poll]

8. **Wrong method or unknown path.** The three surfaces answer; nothing else
   serves records or the manifest. — [LOOM-http-manifest], [LOOM-http-poll],
   [LOOM-http-submit]

## Non-goals

1. **Not a state machine.** First-match scanning, `'*'` wildcards, and guard
   evaluation stay in `loom_core::walk` and the guard combinators; the loop
   does not reimplement matching. — [LOOM-walk], [LOOM-guard]

2. **Not an orchestrator or scheduler.** No queue, no work assignment, no
   central loom list. The weave is peer-to-peer over manifests. —
   [LOOM-weave-no-orchestrator]

3. **Not a trust boundary for upstreams.** An upstream's gate verdict is
   never a substitute for this loom's own. — [LOOM-weave-reverify]

4. **Not an envelope transformer.** No schema upgrade, no payload rewrite. —
   [LOOM-envelope-fields]

5. **No domain knowledge in the engine or adapter.** Transition tables and
   `decide` functions live under `domains/`; the engine and adapter see only
   generic types. — [LOOM-loop], [LOOM-http-manifest]

6. **No retry or backoff policy in the seam.** A failed poll or effect is
   reported; the next pass is the retry. — [LOOM-loop]

7. **No HTTP surface beyond the three routes.** No admin, health, dashboard,
   or debug endpoint under this seam. — [LOOM-http-manifest],
   [LOOM-http-poll], [LOOM-http-submit]

## Checks

Tests 1–7 and 9 are required, and none exist yet: `cargo test -p loom-server`
reports 0 tests. Tests 8, 10, 11 run today with the results stated.

1. **Route set.** `crate::http::tests::route_set_is_closed` sends a request to
   each of `/.well-known/loom.json`, `/records/<type>`, and `POST /records`
   and asserts none answers 404, then sends requests to `/`, `/records/a/b`,
   and `/health` and asserts none of them serves a manifest or an envelope. —
   [LOOM-http-manifest], [LOOM-http-poll], [LOOM-http-submit] — *absent.*

2. **Manifest stability.** `crate::http::tests::manifest_is_stable_and_complete`
   issues two `GET /.well-known/loom.json` requests and asserts all six fields
   are present, both bodies are byte-equal, and the parsed value equals the
   `LoomManifest` the router was built with. — [LOOM-http-manifest],
   [LOOM-manifest] — *absent; the core half already holds via
   `looms_manifest_serializes_all_fields`.*

3. **Poll strictness.** `crate::http::tests::poll_strictly_after_since` seeds
   envelopes at `since - 1`, `since`, and `since + 1`, including one of another
   type, and asserts only the `since + 1` envelope of the requested type is
   returned. — [LOOM-http-poll] — *absent.*

4. **Submit idempotency.** `crate::http::tests::submit_is_idempotent_by_id`
   posts one envelope twice and asserts the store holds one envelope and the
   subsequent poll output is identical for both posts. — [LOOM-http-submit] —
   *absent.*

5. **Pass order.** `crate::engine::tests::pass_runs_stages_in_order` uses a
   recording adapter and asserts the observed sequence is poll, build view,
   decide, walk, then effects. — [LOOM-loop] — *absent.*

6. **Effect order and refusal.** `crate::engine::tests::effects_apply_in_declared_order`
   asserts the adapter sees the row's effects in table order, and
   `crate::engine::tests::refusal_applies_no_effects` asserts zero effect calls
   for a refused walk. — [LOOM-effects], [LOOM-guard] — *absent; the core half
   already holds via `looms_effects_returned_in_declaration_order` and
   `looms_guard_refuses_on_some`.*

7. **No inherited gate.** `crate::engine::tests::upstream_record_is_reverified`
   feeds in an envelope whose `producedBy` names a known loom and whose state a
   guard refuses, and asserts `WalkResult::Refused` with zero effect calls. —
   [LOOM-weave-reverify] — *absent.*

8. **Dependency boundary.** `cargo tree -p loom-core -e normal --prefix none |
   grep -E '^(axum|tokio|reqwest)'` prints nothing; the same command for
   `loom-server` prints `axum v0.8.9`, `tokio v1.54.1`, `reqwest v0.13.5`. —
   [LOOM-http-manifest], [LOOM-loop] — *holds.*

9. **No lints escape.** `cargo clippy --workspace --all-targets -- -D warnings`
   passes under the workspace's `unwrap_used`, `expect_used`, `panic`, and
   `unsafe_code` denies, covering illegal state 10. Late effects of the lint
   set on io code are in scope; the check is about the whole workspace. —
   [LOOM-http-submit], [LOOM-http-poll], [LOOM-loop] — *fails today, on core
   not server: 8 errors — `expect_used` at `crates/core/src/types.rs:122, 123,
   147, 171, 172`, `dead_code` on the test-record fields `guard.rs:88` and
   `walk.rs:64`, and `clippy::question_mark` at `guard.rs:28`.*

10. **Core behaviour still holds.** `cargo test -p loom-core` passes the 25
    tests that back the spec IDs cited above, including both envelope wire
    tests, `looms_manifest_serializes_all_fields`, and
    `looms_effects_returned_in_declaration_order`. — [LOOM-walk], [LOOM-guard],
    [LOOM-effects], [LOOM-envelope-fields], [LOOM-manifest] — *holds: 25
    passed, 0 failed.*

11. **No orchestrator code.** `grep -rnE 'orchestrator|registry'
    crates/server/src` returns no matches, and the only outbound HTTP in the
    wiring module targets a `/.well-known/loom.json` URL. —
    [LOOM-weave-no-orchestrator] — *holds today, vacuously: the crate has no
    wiring module yet, so the second half is unverified until one exists.*
