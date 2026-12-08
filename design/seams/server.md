# The server seam

**Question.** What does the IO layer own, and what must always be true of it?

**Answer.** Server depends on core and adds the IO layer in four modules:
`http` (an axum router serving the manifest, polling records, and accepting
submissions over an in-memory `Store`), `engine` (`run_once()`: poll upstreams,
ingest, `decide`, `walk`, apply effects over a `RecordSet`), `wiring` (a pure
validator over a set of loom manifests), and `domains::{dev, ci}` (transition
tables, guards, and pure `decide_*` strategies). It is the only crate that
depends on `axum` and `tokio`; `reqwest` is its test client only. Core owns
matching and guards; server owns the clock argument, the socket, and the effect
calls. Nothing here is a process: `router()` returns a `Router`, `run_once()`
is a library function, and the crate has no `[[bin]]` and no tick loop.

**Requirement sources.** §2.4–2.6 of `spec/loom.md` define six IDs —
`LOOM-http-manifest`, `LOOM-http-poll`, `LOOM-http-submit`, `LOOM-loop`,
`LOOM-weave-no-orchestrator`, `LOOM-weave-reverify`. Six more IDs from
§2.1–2.3 shape the values the server carries: `LOOM-walk`, `LOOM-guard`,
`LOOM-effects`, `LOOM-envelope-fields`, `LOOM-envelope-poll`, and
`LOOM-manifest` (the three guard combinators `LOOM-guard-all/any/not` stay
entirely in core). All fifteen IDs are named somewhere under `crates/`; the
six server IDs are named in the module and test comments of `http.rs`,
`engine.rs`, `wiring.rs`, and `domains/`.
`spec/README.md` also carries the org rules `http-status-codes-meaningful` and
`http-one-error-shape`; `loom.md` does not require them and the merged adapter
does not implement them (see Checks C14 and the gaps below).

**Status.** The four modules are merged on the `loom2` branch at `07699fd`,
where `cargo test -p loom-server --lib` reports **27 passed, 0 failed**. This
contract branch (`task/seam-server`) carries only `lib.rs` and `domains/mod.rs`,
so `cargo test -p loom-server` in that checkout runs 0 tests. All file, line,
and test citations below are to the integrated tree; the test checks C1–C17
are run there, and run unchanged once this branch is merged. The integrated
suite:

| module | file | tests | IDs named there |
|---|---|---|---|
| HTTP adapter | `crates/server/src/http.rs` | 4 | `LOOM-http-manifest`, `LOOM-http-poll`, `LOOM-http-submit`, `LOOM-manifest`, `LOOM-envelope-poll` |
| main loop | `crates/server/src/engine.rs` | 6 | `LOOM-loop`, `LOOM-weave-no-orchestrator` |
| wiring validator | `crates/server/src/wiring.rs` | 6 | `LOOM-weave-no-orchestrator`, `LOOM-weave-reverify` |
| dev domain | `crates/server/src/domains/dev.rs` | 4 | `LOOM-walk`, `LOOM-guard` |
| ci domain | `crates/server/src/domains/ci.rs` | 7 | `LOOM-walk`, `LOOM-guard` |

What the suite does **not** integrate: `http::Store` is a `Vec<Envelope>` and
`engine::RecordSet<R>` is a separate `HashMap` with no conversion between them
(`http.rs:29`, `engine.rs:18-25`); no production type implements `Upstream`
or `EffectAdapter`, and no production `decide` has the `Fn(&RecordSet<R>, u64)
-> Vec<Event<P>>` shape `run_once` requires (`engine.rs:86-103,116-128`);
`decide_dev`/`decide_ci`
return `Vec<String>` of `"id:kind"`, not `Vec<Event<P>>`, and no parser exists
(`domains/dev.rs:177-202`, `domains/ci.rs:122-148`). The 27 tests prove each
part in isolation, not a running loom.

## Invariants

1. **`LOOM-http-manifest` / `LOOM-http-poll` / `LOOM-http-submit` — the route
   set is closed.** `router()` mounts exactly three routes: `GET
   /.well-known/loom.json`, `POST /records`, and `GET /records/{type}`
   (`http.rs:44-48`). There is no `.fallback` and no other `.route()` call in
   the crate, so any other path is axum's 404 (a known path with the wrong
   method is axum's 405; see Failure classes). Test:
   `http::tests::loom_http_unknown_path_returns_404` asserts `GET
   /not-a-loom-path` is 404 (`http.rs:266-274`).

2. **`LOOM-http-manifest` / `LOOM-manifest` — one manifest value, immutable.**
   `router(manifest: LoomManifest, records: Store)` takes the manifest by value
   and stores it as `Arc<LoomManifest>` in a private `AppState`; the handler
   clones out of the `Arc` (`http.rs:38-60`). No method takes `&mut` to it and
   no route rebuilds it. Test:
   `http::tests::loom_http_manifest_returns_200_with_every_manifest_field`
   asserts HTTP 200 and all six fields equal the value passed to `router`
   (`http.rs:173-198`). The poll and submit handlers never read `consumes` or
   `produces` (see the illegal states table and the "not prevented" list).

3. **`LOOM-http-poll` / `LOOM-envelope-poll` — poll is a strict half-open
   filter.** The predicate is exactly `envelope.envelope_type == record_type &&
   envelope.produced_at > query.since` (`http.rs:80`). `since` is a `u64` and
   is absent-tolerant (`#[serde(default)]` → 0, `http.rs:63-66`). Test:
   `http::tests::loom_http_poll_returns_only_envelopes_produced_after_since`
   seeds `old` (`candidate`, 100), `new` (`candidate`, 200), and `other-type`
   (`finding`, 300), asks for `candidate?since=100`, and asserts the result is
   exactly `[new]` (`http.rs:201-226`). That covers equality-excluded,
   strictly-greater-included, and cross-type-excluded. It does not seed a
   record below `since`, an empty result, or a future `since`.

4. **`LOOM-envelope-fields` — envelopes enter and leave in core wire shape.**
   `poll` returns `Json<Vec<Envelope>>` produced by cloning stored
   `loom_core::Envelope` values (`http.rs:71-86`); `submit` takes
   `Json<Envelope>` (`http.rs:95-98`). The adapter builds no JSON by hand and
   renames no field; the wire names are core's `#[serde(rename = ...)]`
   attributes (`crates/core/src/types.rs:41-61`). Core tests:
   `types::tests::looms_envelope_round_trips_through_json` and
   `types::tests::looms_envelope_uses_wire_field_names`. The HTTP test re-parses
   a poll response as `Vec<Envelope>` (`http.rs:220-222`), so one round trip is
   exercised over the socket as well.

5. **`LOOM-http-submit` — submit is keyed by `id`; the first copy wins.**
   `submit` takes the envelope's `id`, and only pushes when no stored envelope
   has that id (`if !records.iter().any(...) { records.push(envelope) }`,
   `http.rs:100-104`); it answers 201 with `{"id": ...}` on both the first and a
   duplicate post. Test:
   `http::tests::loom_http_submit_returns_201_and_duplicate_id_is_idempotent`
   posts the same body twice, asserts 201 and the echoed id both times, then
   polls and asserts exactly one envelope (`http.rs:228-263`). Because the code
   never replaces, the stored copy keeps its `produced_at`; the test cannot
   distinguish first from last, because both posts are identical.

6. **`LOOM-envelope-fields` / `LOOM-http-submit` — only a fully formed envelope
   reaches the handler.** `submit`'s extractor is `Json<Envelope>`
   (`http.rs:97`), and `Envelope` has seven non-optional fields with no
   `#[serde(default)]` (`crates/core/src/types.rs:41-61`). A body missing `id`,
   `type`, `schemaVersion`, `producedBy`, `producedAt`, `dependsOn`, or
   `record`, or carrying a wrongly typed one, is rejected by the extractor
   before `submit` runs, so the store is untouched. The rejection status is
   axum's (400 for syntax, 422 for data, 415 for the wrong content type);
   `loom.md` fixes the rejection, not the code. No merged test sends a
   malformed body (gap; see Checks).

7. **`LOOM-loop` — one pass has one order.** `run_once` performs exactly: poll
   every upstream and ingest what arrives (`engine.rs:130-135`), build the view
   and call `decide_fn(records, now)` (`engine.rs:138`), then for each event
   `walk()` the named record (`engine.rs:156`), write `new_state`
   (`engine.rs:159`), and apply the returned effects (`engine.rs:161-163`). No
   stage repeats. Tests: `engine::tests::looms_loop_builds_the_view_before_deciding`
   asserts `decide` sees the record ingested in the same pass (`engine.rs:289-307`),
   and `engine::tests::looms_loop_one_pass_moves_queued_to_leased` asserts the
   end-to-end move and result (`engine.rs:265-286`).

8. **`LOOM-effects` — effects run only for `Allowed`, in declaration order.**
   The only `apply()` call is `for effect in &effects` inside the
   `WalkResult::Allowed` arm (`engine.rs:161-163`); `effects` is the vector core
   built from the winning row in row order (`crates/core/src/walk.rs:33-44`,
   test `walk::tests::looms_effects_returned_in_declaration_order`). The
   `Refused` arm only pushes the result (`engine.rs:166`). Tests:
   `engine::tests::looms_loop_applies_effects_in_order` uses
   `["stamp_fence", "notify_worker", "emit_envelope"]` and asserts that exact
   sequence reached the adapter (`engine.rs:310-338`), and
   `engine::tests::looms_loop_refused_event_applies_no_effect` asserts zero
   calls (`engine.rs:359-375`).

9. **`LOOM-walk` / `LOOM-effects` — state moves only through an allowed walk.**
   `set_state` has exactly one call site, `stored.set_state(new_state.clone())`
   inside the `Allowed` arm (`engine.rs:158-160`); the refusal arm never writes.
   Tests: the allowed test asserts the record is `"leased"` (`engine.rs:283`),
   and the refused test asserts it keeps the state it arrived with,
   `"leased"` (`engine.rs:372`), with no effects.

10. **`LOOM-loop` — ingestion is idempotent by id; the first record wins.**
    `RecordSet::ingest` advances the cursor with `max` and inserts with
    `entry(envelope.id).or_insert(envelope.record)` (`engine.rs:44-47`), so a
    re-poll or a duplicate envelope cannot overwrite a record the loop has
    already acted on, and the cursor cannot regress. Test:
    `engine::tests::looms_loop_second_pass_polls_from_the_cursor` runs two
    passes over the same upstream and asserts the set still holds one record
    and the cursor is unchanged (`engine.rs:378-395`).

11. **`LOOM-weave-reverify` — the engine keeps no upstream verdict, so none
    can be inherited.** `ingest` stores only `envelope.record`, keyed by
    `envelope.id`; `produced_by`, `schema_version`, `depends_on`, and
    `envelope_type` are dropped (`engine.rs:44-47`), and `run_once` never reads
    them. Every event is walked against this loom's table (`engine.rs:156`).
    Test: `engine::tests::looms_loop_refused_event_applies_no_effect` ingests an
    envelope whose `produced_by` is `"inbox"` and whose record state makes the
    row miss, then asserts `Refused` and zero effects (`engine.rs:359-375`).
    The test does not name a *known* loom; the code cannot tell one apart,
    because the field is not retained.

12. **`LOOM-loop` — the clock is an argument, read nowhere in the seam.**
    `run_once(..., now: u64)` passes `now` to `decide_fn` (`engine.rs:116-128`,
    `engine.rs:138`). No file under `crates/server/src` references `std::time`,
    `SystemTime`, `Instant`, or `tokio::time` (Check C12). `RecordSet::cursor`
    is derived from `Envelope::produced_at`, which is carried data, not a clock
    read (`engine.rs:45`). Guard purity is core's `Fn(&R, &P) -> Option<String>`
    (`crates/core/src/types.rs:6`). The caller supplies `now`; nothing in this
    crate produces it.

13. **`LOOM-weave-no-orchestrator` / `LOOM-weave-reverify` — the weave is a
    function of manifests, not a registry.** `check_wiring(manifests,
    external_inputs)` computes the produced and external sets from its arguments
    (`wiring.rs:47-52`), then reports a direct self-loop (`wiring.rs:60-65`),
    a consumed type no loom produces and no external input supplies
    (`wiring.rs:72-77`), and an unreachable-loom warning (`wiring.rs:80-85`).
    It performs no IO, keeps no global loom list, and takes no live loom handle.
    Tests: all six in `wiring.rs`; in particular
    `wiring::tests::looms_weave_valid_graph_needs_no_orchestrator` asserts the
    verdict does not depend on a coordinator (`wiring.rs:130-144`) and
    `wiring::tests::looms_weave_self_loop_detected` asserts the self-loop
    refusal (`wiring.rs:153-165`).

14. **`LOOM-walk` / `LOOM-guard` / `LOOM-loop` — domains are tables plus pure
    strategies.** `DEV_TABLE` (`domains/dev.rs:116-175`) and `CI_TABLE`
    (`domains/ci.rs:77-115`) are static `Vec<Transition<_>>` values; each ends
    with a `*/*` row whose `to` is `None` (`dev.rs:167-173`, `ci.rs:107-113`),
    so an unmatched move refuses rather than panics. `decide_dev` and
    `decide_ci` are pure `(&[R], u64) -> Vec<String>` (`dev.rs:188-202`,
    `ci.rs:134-148`); `finish_guard` and `ci_gate_guard` return
    `Option<String>` (`dev.rs:85`, `ci.rs:62`). Tests: 4 in `domains/dev`, 7 in
    `domains/ci`, including the two guard refusals and
    `domains::ci::tests::looms_walk_unknown_move_is_refused`.

15. **The dependency boundary holds.** `loom-core`'s declared dependencies are
    only `serde`/`serde_json` (its normal tree contains no `axum`, `tokio`, or
    `reqwest`); `cargo tree -p loom-server -e normal`
    lists `axum v0.8.9` and `tokio v1.54.1` and does **not** list `reqwest`.
    `reqwest v0.13.5` is a `[dev-dependencies]` entry (`crates/server/Cargo.toml`)
    used only by the HTTP tests (`http.rs:177,208,230,268`). — `LOOM-http-*`,
    `LOOM-loop`; Check C13.

## Illegal states

| Illegal state | Mechanism that prevents it | Evidence |
|---|---|---|
| Two envelopes with one `id` on the submit path | the handler scans for the id and only pushes when absent; there is no update branch | `http.rs:102-104`; test `loom_http_submit_returns_201_and_duplicate_id_is_idempotent` |
| A re-post moving the stored `producedAt` (or any field) | the later body is dropped whole; the first is never replaced | `http.rs:102-104` |
| Poll returning an envelope at `producedAt == since` | the bound is strictly `>` | `http.rs:80`; test `loom_http_poll_...` seeds 100 and asks `since=100` |
| Poll returning another record type | the predicate requires `envelope_type == record_type` | `http.rs:80`; same test's `finding` envelope is excluded |
| A missing `since` becoming an error or "all records" | `#[serde(default)]` makes it 0, so only `producedAt > 0` is returned | `http.rs:63-66` |
| A negative or non-numeric `since` reaching the filter | `since: u64` plus axum's `Query` extractor rejection (400); the handler never runs | `http.rs:66,71-75` |
| A partially formed envelope in the store via submit | `Json<Envelope>` needs all seven fields at their JSON types; core has no defaults | `http.rs:95-98`, `crates/core/src/types.rs:41-61` |
| `apply()` before `walk()`, or for a refusal, or with an extra name | the only call site is after `match walk` and loops over the returned `effects` | `engine.rs:156-163` |
| A state written outside `Allowed::new_state` | the only `set_state` call site is inside the `Allowed` arm | `engine.rs:158-160` |
| A missing record becoming a panic | `get()` returns `Option`; the `let Some(..) else` branch pushes a `Refused` and continues | `engine.rs:149-154` |
| A duplicate upstream id overwriting a moved record | `entry(id).or_insert(record)` keeps the first record | `engine.rs:46`; test `looms_loop_second_pass_polls_from_the_cursor` |
| A cursor moving backwards | `self.cursor = self.cursor.max(envelope.produced_at)` | `engine.rs:45` |
| A poisoned store lock becoming a panic | `lock()` maps poison to 500 with `map_err`; there is no `unwrap` | `http.rs:109-113` |
| `unwrap()`, `expect()`, or `panic!` on IO results | workspace lints deny all three; no server source uses one, and `cargo clippy -p loom-server --all-targets --no-deps -- -D warnings` passes | `Cargo.toml`; Check C11 |

What these mechanisms do **not** prevent (all are legal values today):

- An envelope whose `type` is outside `manifest.consumes` is accepted by
  `submit`; the handler never reads the manifest (`http.rs:95-107`). `loom.md`
  does not require the check.
- `GET /records/{type}` serves a type outside `manifest.produces`; the route
  filters only the store (`http.rs:71-86`).
- Manifest/domain drift: `router()` accepts any `LoomManifest`, and nothing
  compares it with `DEV_TABLE`/`CI_TABLE`, the store, or the endpoint
  (`http.rs:38-49`).
- Direct writes to the store: `Store` and `store()` are `pub` (`http.rs:29-35`),
  and the tests push envelopes directly (`http.rs:213-219`), bypassing
  `submit`'s id check.
- A store/engine split with no bridge: `Vec<Envelope<serde_json::Value>>`
  (`http.rs:29`) versus `RecordSet<R>` (`engine.rs:18-25`); no `From` or
  conversion exists.
- No `Upstream` or `EffectAdapter` implementation; the only `poll`/`apply`
  bodies are test fakes (`engine.rs:205-227`), and `reqwest` appears only in
  HTTP tests.
- No `decide` adapter: domains return `"id:kind"` strings; `run_once` wants
  `Vec<Event<P>>` (`domains/dev.rs:177-178`, `engine.rs:126`); parsing is
  absent, and an id containing `:` would be ambiguous.
- IO cannot fail in the types: `Upstream::poll` returns `Vec<Envelope<R>>` and
  `EffectAdapter::apply` returns `()` (`engine.rs:86-103`); there is no error
  channel.
- Cross-upstream cursor advance: `run_once` polls each upstream with the
  *current* cursor (`engine.rs:132`), which an earlier upstream's batch may
  have raised; a later upstream's older envelope is then excluded by a correct
  `>` filter. The merged suite uses one upstream per pass.
- Any `schema_version` is accepted; `depends_on` is neither validated nor
  resolved (`crates/core/src/types.rs:41-61`).
- No body-size limit, auth, TLS, CORS, rate limit, caching, metrics, or
  structured error body: the adapter returns bare `StatusCode`s
  (`http.rs:71-113`), so the org's `http-one-error-shape` is not implemented.

## Failure classes

| Class | Symptom | Oracle / detection | Evidence |
|---|---|---|---|
| Malformed or incomplete submitted body | axum rejects before `submit`; store unchanged | none in the merged suite (gap) | `http.rs:95-98` |
| Wrong content type on submit | 415 from the `Json` extractor | none (gap) | `http.rs:97` |
| Duplicate submitted id | 201 with the same `{"id": ...}`; one stored envelope | test `loom_http_submit_returns_201_and_duplicate_id_is_idempotent` | `http.rs:102-106,228-263` |
| Unknown path | 404 | test `loom_http_unknown_path_returns_404` | `http.rs:44-48,266-274` |
| Wrong method on a known path | axum's default 405 (no adapter code) | none (gap) | `http.rs:44-48` |
| `since` in the future, or no stored record above it | 200 with `[]`, not an error | none (gap); the filter implies it | `http.rs:71-86` |
| Store lock poisoned | 500, no panic | none (gap) | `http.rs:109-113` |
| Refused transition (guard `Some`, no matching row, or `to: None`) | `WalkResult::Refused { reason }` in the pass results; no effect, no state write | tests `looms_loop_refused_event_applies_no_effect`, `looms_walk_unknown_move_is_refused`; core `looms_walk_no_row_matches_refused`, `looms_guard_refuses_on_some`, `looms_walk_catch_all_refuses_when_no_concrete_match` | `engine.rs:166`, `domains/ci.rs:230-238`, `walk.rs:26-53` |
| `decide` names a record the loom does not hold | one `Refused` with `no record "<id>" to act on`; no effect; the remaining events run | none in the merged suite (the code path exists) | `engine.rs:149-154` |
| Two events for one record in a pass | processed in order against the state left by the previous event; the second may refuse | none (gap) | `engine.rs:142-168` |
| Upstream poll fails or times out | cannot be reported: `poll` returns a batch, so the adapter must answer with an empty `Vec`; the pass proceeds and retries from the cursor next time | no error channel; gap | `engine.rs:86-90,130-135` |
| Effect application fails | cannot be reported: `apply` returns `()`, so a failed effect is invisible to the pass and later effects still run | no error channel; gap | `engine.rs:93-103,161-163` |
| Cross-upstream cursor shadowing | a later upstream's envelope at or below the shared, advanced cursor is never ingested | no test; gap | `engine.rs:132` |
| Unknown effect name | the adapter receives the name from the row; there is no registry and no check | adapter responsibility; no oracle | `engine.rs:161-163`, `crates/core/src/walk.rs:33-44` |

## Non-goals

- **Not a state machine.** First-match scanning, `"*"` wildcards, and guard
  evaluation stay in `loom_core::walk`; `run_once` calls `walk(table, record,
  &kind, &params)` and does not reimplement matching. — `LOOM-walk`,
  `LOOM-guard`; `engine.rs:156`.

- **Not an orchestrator or scheduler.** No queue, no work assignment, no global
  loom list. `check_wiring` is an offline function of the manifests passed to
  it. — `LOOM-weave-no-orchestrator`; `wiring.rs:47-89`.

- **Not a trust boundary for upstreams.** The engine drops `produced_by` and
  never reads an upstream status, because there is no HTTP client in the crate.
  — `LOOM-weave-reverify`; `engine.rs:44-47`.

- **Not an envelope transformer.** Submit stores the `Envelope` verbatim;
  poll clones it out; there is no schema upgrade or payload rewrite. —
  `LOOM-envelope-fields`; `http.rs:100-104`, `http.rs:79-83`.

- **No domain knowledge in the engine, adapter, or wiring module.** `run_once`
  is generic over `R`, `P`, `D`, `U`, `A` (`engine.rs:116-128`); the tables and
  strategies live under `domains/` (`dev.rs:116-202`, `ci.rs:77-148`). —
  `LOOM-loop`, `LOOM-http-*`.

- **No persistence.** The store is one `Vec` behind a `Mutex` in process
  memory (`http.rs:29-35`); no file, database, or socket is opened outside
  tests. A restart loses every submitted envelope. — `LOOM-http-submit`,
  `LOOM-http-poll`.

- **No retry, backoff, timer, or pass scheduler.** There is no `tokio::time`
  use and no binary; the caller supplies `now` and decides when to call
  `run_once`. — `LOOM-loop`; `engine.rs:116-128`; Check C12.

- **No polling client or manifest discovery over HTTP.** `Upstream` is a trait
  (`engine.rs:86-90`); `reqwest` is used only by HTTP tests
  (`http.rs:177,208,230,268`); no code fetches `/.well-known/loom.json`.
  — `LOOM-weave-no-orchestrator`.

- **No HTTP surface beyond the three routes.** No admin, health, dashboard,
  metrics, or debug endpoint; the router has exactly three `.route()` calls and
  no fallback. — `LOOM-http-manifest`, `LOOM-http-poll`, `LOOM-http-submit`;
  `http.rs:44-48`.

- **No auth, TLS, CORS, body limit, rate limit, or cache.** None of these
  appears in `crates/server/src`; `axum` and `tokio` are used bare
  (`Cargo.toml`).

- **No error-shape policy.** Errors are bare `StatusCode`s
  (`http.rs:71-113`); `loom.md` does not require a body, so
  `http-one-error-shape` is out of this seam's scope.

- **Not a process.** No `[[bin]]`, no `main`, no serve loop outside the test
  harness (`http.rs:221-233`); `router()` returns a `Router` for someone else
  to serve.

- **No cross-module glue.** No conversion from `http::Store` to
  `engine::RecordSet`, no `Upstream`/`EffectAdapter` implementation, and no
  `Vec<String>` → `Vec<Event<P>>` adapter exists; the seam defines the parts,
  not their assembly. — see Status.

## Checks

Each command is run from the repository root of the integrated `loom2` tree
(`07699fd`), not from this contract-only `task/seam-server` checkout. `--lib`
excludes doc-tests, which are empty. All commands below were run at `07699fd`
with the expected result unless marked *gap*.

| # | Invariant / claim | Exact command | Expected |
|---|---|---|---|
| C1 | route set closed; unknown path 404 | `cargo test -p loom-server --lib http::tests::loom_http_unknown_path_returns_404` | 1 passed |
| C2 | manifest served with all six fields | `cargo test -p loom-server --lib http::tests::loom_http_manifest_returns_200_with_every_manifest_field` | 1 passed |
| C3 | poll is strictly after `since`, same type | `cargo test -p loom-server --lib http::tests::loom_http_poll_returns_only_envelopes_produced_after_since` | 1 passed |
| C4 | duplicate id is idempotent | `cargo test -p loom-server --lib http::tests::loom_http_submit_returns_201_and_duplicate_id_is_idempotent` | 1 passed |
| C5 | one-pass order and end-to-end move | `cargo test -p loom-server --lib engine::tests::looms_loop` | 6 passed |
| C6 | effects in declaration order | `cargo test -p loom-server --lib engine::tests::looms_loop_applies_effects_in_order` | 1 passed |
| C7 | refusal applies no effect, changes no state | `cargo test -p loom-server --lib engine::tests::looms_loop_refused_event_applies_no_effect` | 1 passed |
| C8 | view built before decide | `cargo test -p loom-server --lib engine::tests::looms_loop_builds_the_view_before_deciding` | 1 passed |
| C9 | manifest-graph checks | `cargo test -p loom-server --lib wiring::tests::looms_weave` | 6 passed |
| C10 | dev and ci tables/guards/strategies | `cargo test -p loom-server --lib domains::` | 11 passed (4 dev + 7 ci) |
| C11 | no unsafe IO panic; server lint-clean | `cargo clippy -p loom-server --all-targets --no-deps -- -D warnings` | no output (pass) |
| C12 | no clock, filesystem, or socket in server | see the fenced commands below | no matches |
| C13 | dependency boundary | see the fenced commands below | core: nothing; server: contains `axum v0.8.9` and `tokio v1.54.1`, no `reqwest`; dev: `reqwest v0.13.5` |
| C14 | whole-workspace lints | `cargo clippy --workspace --all-targets -- -D warnings` | **fails today on core tests only**: 7 errors — `guard.rs:85` unused `state`, `walk.rs:64` unused `id`, `types.rs:122,123,147,171,172` `expect_used`. No server error. |
| C15 | whole server suite | `cargo test -p loom-server --lib` | 27 passed, 0 failed |
| C16 | core suite still holds | `cargo test -p loom-core --lib` | 25 passed, 0 failed |
| C17 | every spec ID is named in code | see the fenced commands below | 15 lines, every count ≥ 1 |
| C18 | no unfilled section marker remains | `grep -cE '^\(To be' design/seams/*.md` | `0` for each file |

Exact commands for the three table rows that need more than one command:

```sh
# C12
! grep -rnE 'std::time|SystemTime|Instant|tokio::time|std::fs|std::net' crates/server/src

# C13
cargo tree -p loom-core -e normal --prefix none | grep -E '^(axum|tokio|reqwest)' || echo 'core: none'
cargo tree -p loom-server -e normal --prefix none | grep -E '^(axum|tokio|reqwest)'
cargo tree -p loom-server -e dev --prefix none | grep -E '^reqwest'

# C17
for id in LOOM-walk LOOM-guard LOOM-guard-all LOOM-guard-any LOOM-guard-not \
          LOOM-effects LOOM-envelope-fields LOOM-envelope-poll LOOM-manifest \
          LOOM-http-manifest LOOM-http-poll LOOM-http-submit LOOM-loop \
          LOOM-weave-no-orchestrator LOOM-weave-reverify; do
  echo "$id $(grep -rl "$id" crates | wc -l)"
done
```

Coverage gaps named above, each with no test in the merged suite: malformed
submit body (Invariant 6's extractor path), wrong content type, wrong method on a known
path, an empty or future-`since` poll, a poisoned lock, `decide` naming a
missing record, two events for one record, a failed upstream poll, a failed
effect, and the cross-upstream cursor advance. The 27 server tests are real but
part-local; the seam is not yet assembled into a running loom (Status).
