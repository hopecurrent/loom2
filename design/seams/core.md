# The core seam

**Question.** What are the pure pieces, and what must always be true of them?

**Reply.** Core is the pure part of loom with zero IO dependencies. It defines
types (`Transition`, `Guard`, `WalkResult`, `WayOut`, `Times`, `Envelope`,
`LoomManifest`, `Stateful`), the table's two readers, `walk()` and
`way_out()`, the standard guard combinators (`all`, `any`, `not`), and the
expressions a definition's conditions are written in (`expr`). Nothing in core
touches the network, the filesystem, or a clock: the times a guard reads are
handed to it. `step`, the store and construction are `loom-engine`'s.

This contract covers `walk()` and the combinators. `way_out()` (the ladder,
decision 0008) and `expr` are covered by the tests in `crates/core/tests/`
(`way_out.rs`, `expr.rs`, `json_record.rs`), not by the invariants below.

**Requirement sources.** Invariants below quote `LOOM-*` IDs from
`spec/loom.md` §2.1–2.3, in the `spec` submodule. The same IDs
head the test groups in `crates/core/src/types.rs`, `walk.rs`, and `guard.rs`.

## Invariants

1. **`LOOM-walk` — array order is the priority order.** `walk` scans the table
   from index 0 and the first row whose `from` (exact or `"*"`) and `event`
   (exact or `"*"`) both match determines the result; no later row is
   consulted. Test: `walk::tests::looms_walk_first_match_wins` (a first row to
   `leased` and a second, failing row to `lost` both match `queued/claim`;
   the result is `Allowed { new_state: "leased", effects: [] }`, the first
   row's target. The test observes the result, not the call count; the body
   returns the first matching row at `walk.rs`, before reaching the
   second row).

2. **`LOOM-walk` — `"*"` matches any value in its column.** A row with
   `from: "*"` matches a record in state `running`; a row with `event: "*"`
   matches the literal event `anything`. Tests:
   `walk::tests::wildcard_from_matches_any_state` and
   `walk::tests::wildcard_event_matches_any_event` (2 tests).

3. **`LOOM-walk` — an unmatched event errors, never allows.** When no row
   matches, `walk` returns `WalkResult::Error`; it cannot return
   `WalkResult::Allowed`. Test: `walk::tests::looms_walk_no_row_matches_error`
   (table has only `queued/claim`; record is `queued`; event is `admit`; the
   result is asserted to be `Error`). Reason string:
   `no transition from "queued" on event "admit"` (`walk.rs`).

4. **`LOOM-walk` — a matching row with no target errors.** A row that matches
   but has `to: None` returns `WalkResult::Error` even when its guard passes.
   Test: `walk::tests::looms_walk_catch_all_errors_when_no_concrete_match`
   (record `running`, event `claim`, matching `*/*` row with `to: None`; the
   result is asserted to be `Error`).

5. **`LOOM-guard` — `None` passes and `Some(reason)` errors with that reason.**
   A guard returning `None` produces `Allowed` to the row's `to`; a guard
   returning `Some("nope")` produces exactly
   `Error { reason: "nope" }` and suppresses the target. Tests:
   `walk::tests::looms_guard_passes_when_none` and
   `walk::tests::looms_guard_errors_on_some`.

6. **`LOOM-guard` — no guard always passes.** A row with `guard: None`
   produces `Allowed` without any predicate being called. Test:
   `walk::tests::looms_no_guard_always_passes` (asserts
   `matches!(result, WalkResult::Allowed { .. })`).

7. **`LOOM-guard-all` — `all` short-circuits on the first error.** `all`
   returns the first `Some(reason)`; the loop returns immediately at the first
   error (`guard.rs`), so later guards are not called. It returns
   `None` when every guard returns `None`; an empty list returns `None`. Tests:
   `guard::tests::looms_guard_all_errors_on_first_failure` (`[error_a,
   error_b]` returns `Some("a")`; the test asserts which reason wins, not the
   call count),
   `guard::tests::looms_guard_all_passes_when_all_pass`,
   `guard::tests::looms_guard_all_errors_when_one_fails`, and
   `guard::tests::looms_guard_all_empty_passes` (4 tests; body at
   `guard.rs`).

8. **`LOOM-guard-any` — `any` passes on the first pass.** `any` returns `None`
   as soon as one guard returns `None` (`guard.rs`); if every guard
   errors, it returns the last error reason; an empty list returns
   `Some("no guard passed")` (`guard.rs`). Tests:
   `guard::tests::looms_guard_any_passes_when_one_passes`,
   `guard::tests::looms_guard_any_short_circuits_on_first_pass`,
   `guard::tests::looms_guard_any_errors_when_all_error`, and
   `guard::tests::looms_guard_any_empty_errors` (4 tests; the empty-list test
   asserts only `is_some()`, not the message; body at `guard.rs`).

9. **`LOOM-guard-not` — `not` inverts both outcomes.** `not(pass)` returns
   `Some("guard passed (negated)")` (message at `guard.rs`; the test asserts
   only `is_some()`); `not(error)` returns `None`; `not(not(pass))` returns
   `None`, because the inner negation yields `Some` and the outer maps `Some` to
   `None`. Tests: `guard::tests::looms_guard_not_inverts_pass_to_error`,
   `guard::tests::looms_guard_not_inverts_error_to_pass`, and
   `guard::tests::looms_guard_not_not_passes_when_original_passes` (3 tests;
   body at `guard.rs`).

10. **`LOOM-effects` — effect names preserve declaration order.** For an
    allowed row, `WalkResult::Allowed::effects` is the row's `effects` slice
    converted to `String`s in the same order, one entry per slice element; a
    row with `effects: &[]` yields an empty vector. Test:
    `walk::tests::looms_effects_returned_in_declaration_order` (row
    `&["stamp_fence", "notify_worker"]` yields the exact vector
    `["stamp_fence", "notify_worker"]`).

    Core's part of `LOOM-effects` stops at ordering and returning the names.
    `step` in `loom-engine` returns each as an envelope produced, and a host
    carries it out (decision 0013); both are non-goals here.

11. **`LOOM-envelope-fields` — all seven required fields are present; six
    survive JSON.** `Envelope` declares `id`, `envelope_type`,
    `schema_version`, `produced_by`, `produced_at`, `depends_on`, and `record`
    as non-`Option` fields, and an eighth, `input`, as an optional one (on an
    effect's envelope, the fields of the record that opened its way out) (`types.rs`).
    `types::tests::looms_envelope_round_trips_through_json` constructs all seven
    and asserts that `id`, `envelope_type`, `schema_version`, `produced_by`,
    `produced_at`, and `depends_on` are unchanged after serialize/deserialize;
    it does not assert the round-tripped `record`.
    `types::tests::looms_envelope_uses_wire_field_names` decodes JSON member
    names `type`, `schemaVersion`, `producedBy`, `producedAt`, and `dependsOn`
    into the renamed Rust fields (`#[serde(rename = ...)]` at `types.rs`)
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
| A `WalkResult` that is both allowed and errored, or an `Allowed` with no target/effects | `WalkResult` is an enum with two exclusive variants; `Allowed` has required `new_state: String` and `effects: Vec<String>` fields, `Error` has a required `reason: String` | `crates/core/src/types.rs` |
| An `Allowed` carrying a `&'static str` where a `String` is required (or vice versa) | The fields are concrete `String`/`Vec<String>`, not generic over `AsRef<str>` | `crates/core/src/types.rs` |
| A `walk` call that calls `Stateful::set_state` or takes `&mut R` | `walk` takes `record: &R`; `Stateful::set_state` requires `&mut self`, so `walk` cannot call it | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |
| A `Transition` row missing `guard`, `to`, or `effects` | `Transition` has no `Default` and no `Option<Option<..>>` trick; all five fields are required in a struct literal, and `guard`/`to` are the only optional fields | `crates/core/src/types.rs` |
| A transition name that borrows data it does not own | `from` and `event` are `String`, `to` is `Option<String>`, `effects` is `Vec<String>`: a row owns its names, so a table can be built at run time from a definition | `crates/core/src/types.rs` |
| A guard, table, record, and params with mismatched types | `Guard<R, P>` is the field type in `Transition<R, P>`, and `walk<R: Stateful, P>` and `way_out<R: Stateful, P>` take `&[Transition<R, P>]` with `record: &R` and `params: &P`; one call admits only one `R` and one `P` | `crates/core/src/types.rs`, `crates/core/src/types.rs`, `crates/core/src/walk.rs` |
| A guard that writes through `&mut` to the record, the input or params | The guard is `Fn(&R, Option<&Envelope>, &P, Times) -> Option<String> + Send + Sync`; safe code cannot obtain `&mut` from a shared reference, so direct writes do not compile (interior mutability is a failure class, not prevented) | `crates/core/src/types.rs` |
| A guard closure that needs `FnMut` or `FnOnce` state | The bound is `Fn`, not `FnMut` or `FnOnce` | `crates/core/src/types.rs` |
| A guard that is not `'static` (borrows the caller's stack) | `Guard` is `Box<dyn Fn(..)>`, which defaults to `+ 'static`; combinators also state `R: 'static, P: 'static` | `crates/core/src/types.rs`, `crates/core/src/guard.rs` |
| Calling a guard, or reading `guard`/`to`, without a matching record type | `Transition::guard` and `Transition::to` are only reachable through a `Transition<R, P>` produced for the same `R` that `walk` is given | `crates/core/src/types.rs` |
| An `Envelope` with a missing required field | None of its seven required fields is `Option` or has `#[serde(default)]`; struct literals must supply all fields and serde decoding rejects missing ones. `input` is optional and defaults to none | `crates/core/src/types.rs` |
| A `LoomManifest` with a missing field | All six fields are required `String`/`Vec<String>` values | `crates/core/src/types.rs` |
| A record passed to `walk` that has no state at all | `walk<R: Stateful>` requires `R: Stateful`, hence a `state(&self) -> &str` implementation | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |

What the types do **not** prevent (these are legal values; see the failure
classes for detection):

- **`Transition::to` naming a state that no row's `from` matches.** `to` is an
  arbitrary `String`; core has no state registry, so this compiles and
  `walk` may return `Allowed` toward a state nothing leaves. (This is the one
  illegal-looking state the type system does not cover.)
- `from`, `event`, or `to` typos, duplicate matching rows, an empty table, a
  table with dead rows, and a table with no path out of a state.
- An `effects` name that no leaf carries out, or an effect declared on a row
  whose `to` is `None` (ignored, because the error arm never reads
  `row.effects`).
- A `Stateful::state()` value that does not appear in any `from`.
- An unsupported `Envelope::schema_version`.
- A guard that panics, blocks, or is impure through interior mutability or a
  global.
- Extra JSON fields on an `Envelope`: serde ignores unknown fields by default
  (no `deny_unknown_fields` attribute at `types.rs`).

## Failure classes

| Class | Symptom | Where/how it is detected | Evidence |
|---|---|---|---|
| Guard error | `WalkResult::Error { reason }` carrying the guard's own string | Caller matches `Error`; check C5 asserts `"nope"` is preserved verbatim | `crates/core/src/walk.rs` |
| No matching row | `WalkResult::Error` with `reason` `no transition from "<state>" on event "<event>"` (both values debug-quoted) | Caller matches `Error`; check C3 asserts the variant | `crates/core/src/walk.rs` |
| Event-name typo | Same no-matching-row error as above; the `"*"`-event row, if any, still matches | Caller reads the reason string; check C3 covers the no-row path | `crates/core/src/walk.rs` |
| Matching row with `to: None` | `WalkResult::Error` with the same `no transition from ...` reason; the row's `effects` are not returned | Caller matches `Error`; check C4 asserts the variant; the error arm never reads `row.effects` | `crates/core/src/walk.rs` |
| State typo / dead end | One `walk` may return `Allowed` to a state no row leaves; the next `walk` returns the no-matching-row error | Detected only on the next `walk`, as C3's error; core has no graph validator | `crates/core/src/types.rs`, `crates/core/src/walk.rs` |
| Row shadowing | An earlier broad row (`*/*` or `*` in one column) wins and a later specific row is unreachable; the result looks like a valid transition | Detected only by asserting the intended target; C1 proves first-match behavior, not that the row order is correct | `crates/core/src/walk.rs` |
| Forgotten state write | `Allowed` is returned but the caller never calls `set_state`; the same event can be allowed again and effects can be requested again | Caller's responsibility; `walk` never calls `set_state` (it only has `&R`) | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |
| Unknown effect | `Allowed::effects` contains a name no leaf carries out | Construction's and the host's responsibility (`loom-engine`, decisions 0015 and 0017); core only copies the names (`row.effects.iter().map(|e| e.to_string())`) | `crates/core/src/walk.rs` |
| Guard panic | The panic unwinds out through `walk` from the guard call; core has no `catch_unwind` | Caller/test harness sees the panic. The workspace `clippy::panic = "deny"` lint covers core's own source, not a caller-supplied `Box<dyn Fn>` | `crates/core/src/walk.rs`, `Cargo.toml` |
| Guard non-termination | `walk` never returns; there is no timeout, deadline, or cancellation | Caller observes a hang; core has no time APIs (no `std::time`) | `crates/core/src/walk.rs` |
| Guard impurity | The same `(record, input, params, times)` can produce different outcomes across calls via `RefCell`, atomics, or globals | Not detected; the `Fn` signature only blocks direct `&mut` writes | `crates/core/src/types.rs` |
| Envelope decode failure | Missing required field or wrong JSON type produces `serde_json::Error` at the parse site | Caller's parse boundary; core tests cover only successful round trips | `crates/core/src/types.rs` |
| Schema-version mismatch | Any `u32` is accepted; no compatibility check exists | Consumer policy, not core; `schema_version` is carried but never compared | `crates/core/src/types.rs` |

## Non-goals

- **Persistence and state storage.** Core has no database, no file access, and
  no call to `Stateful::set_state`. The caller owns the record and must write
  `new_state` itself. Evidence: `grep -rn "std::fs" crates/core/src` returns
  nothing, and `walk` takes `record: &R`.
- **Scheduling and clocks.** Core has no `std::time`, timer, deadline, or
  `now()`. A guard is handed `Times` (the time now and when the record entered
  its state) and reads no clock. `Envelope::produced_at` is a stored `u64`
  cursor, not a clock read.
  Evidence: `grep -rn "std::time\|Instant\|SystemTime" crates/core/src` returns
  nothing.
- **Network and HTTP.** Core has no socket, client, or server (`grep -rn
  "std::net" crates/core/src` returns nothing); `LoomManifest::endpoint` is a
  string, not a listener. Serving `/.well-known/loom.json` and the HTTP
  endpoints is server work (`LOOM-http-*`). Evidence: `cargo tree -p
  loom-core --edges normal --depth 1` lists exactly `serde` and `serde_json`.
- **Effect application.** Core orders and returns effect names. `step` in
  `loom-engine` returns each as an envelope produced, and a host carries it out
  (decision 0013).
- **`step`.** Core does not place arrivals, keep records, poll upstreams or
  decide when to wake: that is `loom-engine`'s `step` and the hosts'.
- **Envelope production, polling, and ingestion.** `LOOM-envelope-poll`'s
  timestamp filter, `LOOM-http-submit`, and duplicate-ID idempotence are server
  behavior; core only defines the envelope shape.
- **Manifest serving and weave discovery.** Core serializes `LoomManifest`; it
  does not serve it, register looms, discover peers, or reverify upstream
  records (`LOOM-weave-*`).
- **Transition-table validation.** Core does not check that `to`/`from` names
  exist, that rows are reachable, that states have exits, or that effects are
  known. Construction in `loom-engine` does. See the "does not prevent" list
  above.
- **Guard purity and termination enforcement.** The guard's `Fn` signature
  blocks direct mutation of its arguments but does not block interior
  mutability, globals, panics, or infinite loops.
- **Concurrency, locking, and deduplication.** Core has no locks, atomics, or
  envelope-ID index.
- **Schema migration.** `schema_version` is carried, never validated or
  upgraded.
- **Logging, retries, authentication, and metrics.** Core has no such code.

## Checks

Each command is run from the repository root. `--lib` restricts the run to the
core unit tests; the integration tests in `crates/core/tests/` cover
`way_out()` and `expr`, not these invariants.

| # | Invariant | Exact command | Expected |
|---|---|---|---|
| C1 | `LOOM-walk` first match wins | `cargo test -p loom-core --lib walk::tests::looms_walk_first_match_wins` | 1 passed |
| C2 | `LOOM-walk` wildcards | `cargo test -p loom-core --lib walk::tests::wildcard` | 2 passed |
| C3 | `LOOM-walk` unmatched event errors | `cargo test -p loom-core --lib walk::tests::looms_walk_no_row_matches_error` | 1 passed |
| C4 | `LOOM-walk` matching row with `to: None` errors | `cargo test -p loom-core --lib walk::tests::looms_walk_catch_all_errors_when_no_concrete_match` | 1 passed |
| C5 | `LOOM-guard` `None` passes, `Some` errors | `cargo test -p loom-core --lib walk::tests::looms_guard_` | 2 passed |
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

Two stale code comments, not invariant failures: the doc comments of `all`,
`any` and `not` in `guard.rs` still say "Stub — panics" above bodies that return values,
and `guard.rs` `all`/`any`/`not` cite `LOOM-guard-all`/`-any`/`-not` in
doc-comments while `types.rs` and `walk.rs` carry the tests. Both are doc debt
in the crate, not claims in this contract.
