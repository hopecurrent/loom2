# The core seam

**Question.** What are the pure pieces, and what must always be true of them?

**Answer.** Core is the pure engine with zero IO dependencies. It defines
types (`Transition`, `Guard`, `WalkResult`, `Envelope`, `LoomManifest`, `Event`,
`Stateful`), the `walk()` interpreter, and the standard guard combinators
(`all`, `any`, `not`). Nothing in core touches the network, the filesystem, or
a clock.

**Requirement sources.** Invariants below quote `LOOM-*` IDs from
`spec/loom.md` §2.1–2.3; that file is present in this repository. The same IDs
head the test groups in `crates/core/src/types.rs`, `walk.rs`, and `guard.rs`.

## Invariants

1. **`LOOM-walk` — array order is the priority order.** `walk` scans the table
   from index 0 and the first row whose `from` (exact or `"*"`) and `event`
   (exact or `"*"`) both match determines the result; no later row is
   consulted. Test: `walk::tests::looms_walk_first_match_wins` (a first row to
   `leased` and a second, refusing row to `lost` both match `queued/claim`;
   the result is `Allowed { new_state: "leased", effects: [] }`, the first
   row's target. The test observes the result, not the call count; the body
   returns the first matching row at `walk.rs:32-44`, before reaching the
   second row).

2. **`LOOM-walk` — `"*"` matches any value in its column.** A row with
   `from: "*"` matches a record in state `running`; a row with `event: "*"`
   matches the literal event `anything`. Tests:
   `walk::tests::wildcard_from_matches_any_state` and
   `walk::tests::wildcard_event_matches_any_event` (2 tests).

3. **`LOOM-walk` — an unmatched event refuses, never allows.** When no row
   matches, `walk` returns `WalkResult::Refused`; it cannot return
   `WalkResult::Allowed`. Test: `walk::tests::looms_walk_no_row_matches_refused`
   (table has only `queued/claim`; record is `queued`; event is `admit`; the
   result is asserted to be `Refused`). Reason string:
   `no transition from "queued" on event "admit"` (`walk.rs:47-53`).

4. **`LOOM-walk` — a matching row with no target refuses.** A row that matches
   but has `to: None` returns `WalkResult::Refused` even when its guard passes.
   Test: `walk::tests::looms_walk_catch_all_refuses_when_no_concrete_match`
   (record `running`, event `claim`, matching `*/*` row with `to: None`; the
   result is asserted to be `Refused`).

5. **`LOOM-guard` — `None` passes and `Some(reason)` refuses with that reason.**
   A guard returning `None` produces `Allowed` to the row's `to`; a guard
   returning `Some("nope")` produces exactly
   `Refused { reason: "nope" }` and suppresses the target. Tests:
   `walk::tests::looms_guard_passes_when_none` and
   `walk::tests::looms_guard_refuses_on_some`.

6. **`LOOM-guard` — no guard always passes.** A row with `guard: None`
   produces `Allowed` without any predicate being called. Test:
   `walk::tests::looms_no_guard_always_passes` (asserts
   `matches!(result, WalkResult::Allowed { .. })`).

7. **`LOOM-guard-all` — `all` short-circuits on the first refusal.** `all`
   returns the first `Some(reason)`; the loop returns immediately at the first
   refusal (`guard.rs:11-16`), so later guards are not called. It returns
   `None` when every guard returns `None`; an empty list returns `None`. Tests:
   `guard::tests::looms_guard_all_refuses_on_first_failure` (`[refuse_a,
   refuse_b]` returns `Some("a")`; the test asserts which reason wins, not the
   call count),
   `guard::tests::looms_guard_all_passes_when_all_pass`,
   `guard::tests::looms_guard_all_refuses_when_one_fails`, and
   `guard::tests::looms_guard_all_empty_passes` (4 tests; body at
   `guard.rs:9-18`).

8. **`LOOM-guard-any` — `any` passes on the first pass.** `any` returns `None`
   as soon as one guard returns `None` (`guard.rs:28-29`); if every guard
   refuses, it returns the last refusal reason; an empty list returns
   `Some("no guard passed")` (`guard.rs:33`). Tests:
   `guard::tests::looms_guard_any_passes_when_one_passes`,
   `guard::tests::looms_guard_any_short_circuits_on_first_pass`,
   `guard::tests::looms_guard_any_refuses_when_all_refuse`, and
   `guard::tests::looms_guard_any_empty_refuses` (4 tests; the empty-list test
   asserts only `is_some()`, not the message; body at `guard.rs:24-35`).

9. **`LOOM-guard-not` — `not` inverts both outcomes.** `not(pass)` returns
   `Some("guard passed (negated)")` (message at `guard.rs:43`; the test asserts
   only `is_some()`); `not(refuse)` returns `None`; `not(not(pass))` returns
   `None`, because the inner negation yields `Some` and the outer maps `Some` to
   `None`. Tests: `guard::tests::looms_guard_not_inverts_pass_to_refuse`,
   `guard::tests::looms_guard_not_inverts_refuse_to_pass`, and
   `guard::tests::looms_guard_not_not_passes_when_original_passes` (3 tests;
   body at `guard.rs:40-47`).

10. **`LOOM-effects` — effect names preserve declaration order.** For an
    allowed row, `WalkResult::Allowed::effects` is the row's `effects` slice
    converted to `String`s in the same order, one entry per slice element; a
    row with `effects: &[]` yields an empty vector. Test:
    `walk::tests::looms_effects_returned_in_declaration_order` (row
    `&["stamp_fence", "notify_worker"]` yields the exact vector
    `["stamp_fence", "notify_worker"]`).

    Core's part of `LOOM-effects` stops at ordering and returning the names.
    The spec sentence "the engine MUST call the adapter's `apply()`" is not
    satisfied by `walk`, which has no adapter parameter (`walk.rs:12-17`);
    that call belongs to the server loop, which is a non-goal here.

11. **`LOOM-envelope-fields` — all seven required fields are present; six
    survive JSON.** `Envelope` declares `id`, `envelope_type`,
    `schema_version`, `produced_by`, `produced_at`, `depends_on`, and `record`
    as non-`Option` fields (`types.rs:41-61`).
    `types::tests::looms_envelope_round_trips_through_json` constructs all seven
    and asserts that `id`, `envelope_type`, `schema_version`, `produced_by`,
    `produced_at`, and `depends_on` are unchanged after serialize/deserialize;
    it does not assert the round-tripped `record`.
    `types::tests::looms_envelope_uses_wire_field_names` decodes JSON member
    names `type`, `schemaVersion`, `producedBy`, `producedAt`, and `dependsOn`
    into the renamed Rust fields (`#[serde(rename = ...)]` at `types.rs:45-58`)
    and asserts four of them (`envelope_type`, `produced_by`,
    `schema_version`, `produced_at`). Both tests are required for this
    invariant: the first fixes the field set, the second fixes the wire names.

12. **`LOOM-manifest` — all manifest fields survive JSON.** A
    `LoomManifest` constructed with `name`, `id`, `consumes`, `produces`,
    `gate`, and `endpoint` serializes and deserializes with all six values
    unchanged. Test: `types::tests::looms_manifest_serializes_all_fields`.

## Illegal states

These are values that cannot be constructed in safe Rust because of the type
definitions. They are compile-time facts, not runtime checks.

| Illegal state | How the type system prevents it | Evidence |
|---|---|---|
| A `WalkResult` that is both allowed and refused, or an `Allowed` with no target/effects | `WalkResult` is an enum with two exclusive variants; `Allowed` has required `new_state: String` and `effects: Vec<String>` fields, `Refused` has a required `reason: String` | `crates/core/src/types.rs:24-37` |
| An `Allowed` carrying a `&'static str` where a `String` is required (or vice versa) | The fields are concrete `String`/`Vec<String>`, not generic over `AsRef<str>` | `crates/core/src/types.rs:26-31` |
| A `walk` call that calls `Stateful::set_state` or takes `&mut R` | `walk` takes `record: &R`; `Stateful::set_state` requires `&mut self`, so `walk` cannot call it | `crates/core/src/walk.rs:12-17`, `crates/core/src/types.rs:92-97` |
| A `Transition` row missing `guard`, `to`, or `effects` | `Transition` has no `Default` and no `Option<Option<..>>` trick; all five fields are required in a struct literal, and `guard`/`to` are the only optional fields | `crates/core/src/types.rs:9-20` |
| A transition name that points at runtime-built or dangling data | `from`, `event`, and `to` are `&'static str`; `effects` is `&'static [&'static str]` | `crates/core/src/types.rs:11-19` |
| A guard, table, record, and params with mismatched types | `Guard<R, P>` is the field type in `Transition<R, P>`, and `walk<R: Stateful, P>` takes `&[Transition<R, P>]` with `record: &R` and `params: &P`; one `walk` call admits only one `R` and one `P` | `crates/core/src/types.rs:6`, `crates/core/src/types.rs:9`, `crates/core/src/walk.rs:12-17` |
| A guard that writes through `&mut` to the record or params | The guard is `Fn(&R, &P) -> Option<String>`; safe code cannot obtain `&mut` from a shared reference, so direct writes do not compile (interior mutability is a failure class, not prevented) | `crates/core/src/types.rs:6` |
| A guard closure that needs `FnMut` or `FnOnce` state | The bound is `Fn`, not `FnMut` or `FnOnce` | `crates/core/src/types.rs:6` |
| A guard that is not `'static` (borrows the caller's stack) | `Guard` is `Box<dyn Fn(..)>`, which defaults to `+ 'static`; combinators also state `R: 'static, P: 'static` | `crates/core/src/types.rs:6`, `crates/core/src/guard.rs:9,24,40` |
| Calling a guard, or reading `guard`/`to`, without a matching record type | `Transition::guard` and `Transition::to` are only reachable through a `Transition<R, P>` produced for the same `R` that `walk` is given | `crates/core/src/types.rs:9-17` |
| An `Envelope` with a missing required field | None of its seven fields is `Option` or has `#[serde(default)]`; struct literals must supply all fields and serde decoding rejects missing ones | `crates/core/src/types.rs:41-61` |
| A `LoomManifest` with a missing field | All six fields are required `String`/`Vec<String>` values | `crates/core/src/types.rs:65-78` |
| A record passed to `walk` that has no state at all | `walk<R: Stateful>` requires `R: Stateful`, hence a `state(&self) -> &str` implementation | `crates/core/src/walk.rs:12`, `crates/core/src/types.rs:92-97` |

What the types do **not** prevent (these are legal values; see the failure
classes for detection):

- **`Transition::to` naming a state that no row's `from` matches.** `to` is an
  arbitrary `&'static str`; core has no state registry, so this compiles and
  `walk` may return `Allowed` toward a state nothing leaves. (This is the one
  illegal-looking state the type system does not cover.)
- `from`, `event`, or `to` typos, duplicate matching rows, an empty table, a
  table with dead rows, and a table with no path out of a state.
- An `effects` name that no adapter handles, or an effect declared on a row
  whose `to` is `None` (ignored, because the refusal arm never reads
  `row.effects`).
- A `Stateful::state()` value that does not appear in any `from`.
- An `Event<P>` whose `kind` or `params` does not correspond to any row: `walk`
  takes `event: &str` and `params: &P` separately and never accepts an
  `Event<P>`, so nothing ties `Event::kind` to `row.event` at compile time.
- An unsupported `Envelope::schema_version`.
- A guard that panics, blocks, or is impure through interior mutability or a
  global.
- Extra JSON fields on an `Envelope`: serde ignores unknown fields by default
  (no `deny_unknown_fields` attribute at `types.rs:41-61`).

## Failure classes

| Class | Symptom | Where/how it is detected | Evidence |
|---|---|---|---|
| Guard refusal | `WalkResult::Refused { reason }` carrying the guard's own string | Caller matches `Refused`; check C5 asserts `"nope"` is preserved verbatim | `crates/core/src/walk.rs:26-30` |
| No matching row | `WalkResult::Refused` with `reason` `no transition from "<state>" on event "<event>"` (both values debug-quoted) | Caller matches `Refused`; check C3 asserts the variant | `crates/core/src/walk.rs:47-53` |
| Event-name typo | Same no-matching-row refusal as above; the `"*"`-event row, if any, still matches | Caller reads the reason string; check C3 covers the no-row path | `crates/core/src/walk.rs:20,47-53` |
| Matching row with `to: None` | `WalkResult::Refused` with the same `no transition from ...` reason; the row's `effects` are not returned | Caller matches `Refused`; check C4 asserts the variant; the refusal arm never reads `row.effects` | `crates/core/src/walk.rs:32-44` |
| State typo / dead end | One `walk` may return `Allowed` to a state no row leaves; the next `walk` returns the no-matching-row refusal | Detected only on the next `walk`, as C3's refusal; core has no graph validator | `crates/core/src/types.rs:11-17`, `crates/core/src/walk.rs:18-53` |
| Row shadowing | An earlier broad row (`*/*` or `*` in one column) wins and a later specific row is unreachable; the result looks like a valid transition | Detected only by asserting the intended target; C1 proves first-match behavior, not that the row order is correct | `crates/core/src/walk.rs:18-32` |
| Forgotten state write | `Allowed` is returned but the caller never calls `set_state`; the same event can be allowed again and effects can be requested again | Caller's responsibility; `walk` never calls `set_state` (it only has `&R`) | `crates/core/src/walk.rs:12-17`, `crates/core/src/types.rs:92-97` |
| Unknown effect | `Allowed::effects` contains a name the adapter cannot apply | Adapter responsibility; core only copies the names (`row.effects.iter().map(|e| e.to_string())`) | `crates/core/src/walk.rs:33-36` |
| Guard panic | The panic unwinds out through `walk` from the guard call; core has no `catch_unwind` | Caller/test harness sees the panic. The workspace `clippy::panic = "deny"` lint covers core's own source, not a caller-supplied `Box<dyn Fn>` | `crates/core/src/walk.rs:26-30`, `Cargo.toml` |
| Guard non-termination | `walk` never returns; there is no timeout, deadline, or cancellation | Caller observes a hang; core has no time APIs (no `std::time`) | `crates/core/src/walk.rs:18-53` |
| Guard impurity | The same `(record, params)` can produce different outcomes across calls via `RefCell`, atomics, or globals | Not detected; the `Fn(&R, &P)` signature only blocks direct `&mut` writes | `crates/core/src/types.rs:6` |
| Envelope decode failure | Missing required field or wrong JSON type produces `serde_json::Error` at the parse site | Caller's parse boundary; core tests cover only successful round trips | `crates/core/src/types.rs:41-61` |
| Schema-version mismatch | Any `u32` is accepted; no compatibility check exists | Consumer policy, not core; `schema_version` is carried but never compared | `crates/core/src/types.rs:47-49` |

## Non-goals

- **Persistence and state storage.** Core has no database, no file access, and
  no call to `Stateful::set_state`. The caller owns the record and must write
  `new_state` itself. Evidence: `grep -rn "std::fs" crates/core/src` returns
  nothing, and `walk` takes `record: &R`.
- **Scheduling and clocks.** Core has no `std::time`, timer, deadline, or
  `now()`. `Envelope::produced_at` is a stored `u64` cursor, not a clock read.
  Evidence: `grep -rn "std::time\|Instant\|SystemTime" crates/core/src` returns
  nothing.
- **Network and HTTP.** Core has no socket, client, or server (`grep -rn
  "std::net" crates/core/src` returns nothing); `LoomManifest::endpoint` is a
  string, not a listener. Serving `/.well-known/loom.json` and the HTTP
  endpoints is server work (`LOOM-http-*`). Evidence: `cargo tree -p
  loom-core --edges normal --depth 1` lists exactly `serde` and `serde_json`.
- **Effect application.** Core orders and returns effect names; it does not
  call an adapter's `apply()`. The `LOOM-effects` requirement's adapter call is
  server work (`crates/server`), not core.
- **`decide()` and the main loop.** Core defines `Event<P>` but does not build
  views, call `decide()`, poll upstreams, or run the `LOOM-loop` pass.
- **Envelope production, polling, and ingestion.** `LOOM-envelope-poll`'s
  timestamp filter, `LOOM-http-submit`, and duplicate-ID idempotence are server
  behavior; core only defines the envelope shape.
- **Manifest serving and weave discovery.** Core serializes `LoomManifest`; it
  does not serve it, register looms, discover peers, or reverify upstream
  records (`LOOM-weave-*`).
- **Transition-table validation.** Core does not check that `to`/`from` names
  exist, that rows are reachable, that states have exits, or that effects are
  known. See the "does not prevent" list above.
- **Guard purity and termination enforcement.** The `Fn(&R, &P)` signature
  blocks direct mutation of its arguments but does not block interior
  mutability, globals, panics, or infinite loops.
- **Concurrency, locking, and deduplication.** Core has no locks, atomics, or
  envelope-ID index.
- **Schema migration.** `schema_version` is carried, never validated or
  upgraded.
- **Logging, retries, authentication, and metrics.** Core has no such code.

## Checks

Each command is run from the repository root. `--lib` restricts the run to the
core unit tests; `crates/core` has no integration tests, and
`cargo test -p loom-core` reports `running 0 tests` for `Doc-tests loom_core`.

| # | Invariant | Exact command | Expected |
|---|---|---|---|
| C1 | `LOOM-walk` first match wins | `cargo test -p loom-core --lib walk::tests::looms_walk_first_match_wins` | 1 passed |
| C2 | `LOOM-walk` wildcards | `cargo test -p loom-core --lib walk::tests::wildcard` | 2 passed |
| C3 | `LOOM-walk` unmatched event refuses | `cargo test -p loom-core --lib walk::tests::looms_walk_no_row_matches_refused` | 1 passed |
| C4 | `LOOM-walk` matching row with `to: None` refuses | `cargo test -p loom-core --lib walk::tests::looms_walk_catch_all_refuses_when_no_concrete_match` | 1 passed |
| C5 | `LOOM-guard` `None` passes, `Some` refuses | `cargo test -p loom-core --lib walk::tests::looms_guard_` | 2 passed |
| C6 | `LOOM-guard` no guard passes | `cargo test -p loom-core --lib walk::tests::looms_no_guard_always_passes` | 1 passed |
| C7 | `LOOM-guard-all` short-circuits | `cargo test -p loom-core --lib guard::tests::looms_guard_all` | 4 passed |
| C8 | `LOOM-guard-any` passes on first pass | `cargo test -p loom-core --lib guard::tests::looms_guard_any` | 4 passed |
| C9 | `LOOM-guard-not` inverts | `cargo test -p loom-core --lib guard::tests::looms_guard_not` | 3 passed |
| C10 | `LOOM-effects` preserves order | `cargo test -p loom-core --lib walk::tests::looms_effects_returned_in_declaration_order` | 1 passed |
| C11 | `LOOM-envelope-fields` round trip and wire names | `cargo test -p loom-core --lib types::tests::looms_envelope` | 2 passed |
| C12 | `LOOM-manifest` round trip | `cargo test -p loom-core --lib types::tests::looms_manifest` | 1 passed |

The full core unit suite is `cargo test -p loom-core --lib` (25 tests: 5 in
`types`, 9 in `walk`, 11 in `guard`). Every required section above is complete;
no placeholder text remains.

Two stale code comments, not invariant failures: `guard.rs:8`, `guard.rs:23`,
and `guard.rs:39` still say "Stub — panics" above bodies that return values,
and `guard.rs` `all`/`any`/`not` cite `LOOM-guard-all`/`-any`/`-not` in
doc-comments while `types.rs` and `walk.rs` carry the tests. Both are doc debt
in the crate, not claims in this contract.
