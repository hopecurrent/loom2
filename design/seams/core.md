# The core seam

**Question.** What are the pure pieces, and what must always be true of them?

**Reply.** Core is the pure part of loom with zero IO dependencies. It defines
types (`Transition`, `Guard`, `WayOut`, `Times`, `Envelope`,
`LoomManifest`, `Stateful`), the table's reader, `way_out()`, the standard
guard combinators (`all`, `any`, `not`), and the
expressions a definition's conditions are written in (`expr`). Nothing in core
touches the network, the filesystem, or a clock: the times a guard reads are
handed to it. `step`, the store and construction are `loom-engine`'s.

This contract covers `way_out()` and the combinators. The rest of
`way_out()`'s ladder (decision 0008) and `expr` are covered by the tests in
`crates/core/tests/` (`way_out.rs`, `expr.rs`, `json_record.rs`), not by the
invariants below.

**Requirement sources.** Invariants below quote `LOOM-*` IDs from
`specs/loom.md` §2.1–2.3. The same IDs
head the test groups in `crates/core/src/types.rs` and `guard.rs`, and the
tests in `crates/core/tests/`.

## Invariants

1. **`LOOM-guard` — `None` opens a row and `Some(reason)` closes it.** A
   row from the record's state whose guard returns `None` is open, and
   `way_out` returns `WayOut::Open` to the row's `to`; a guard returning
   `Some(reason)` closes the row, and when no row from the state is open the
   record stays (`WayOut::Stays`). Tests, in `crates/core/tests/way_out.rs`:
   `looms_ladder_way_out_guards_choose_between_rows_of_one_state` and
   `looms_ladder_way_out_stays_when_no_row_is_open`.

2. **`LOOM-guard` — no guard is always open.** A row with `guard: None` is
   open without any predicate being called. Test:
   `looms_ladder_way_out_moves_by_the_one_open_row` in
   `crates/core/tests/way_out.rs`.

3. **`LOOM-guard-all` — `all` short-circuits on the first error.** `all`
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

4. **`LOOM-guard-any` — `any` passes on the first pass.** `any` returns `None`
   as soon as one guard returns `None` (`guard.rs`); if every guard
   errors, it returns the last error reason; an empty list returns
   `Some("no guard passed")` (`guard.rs`). Tests:
   `guard::tests::looms_guard_any_passes_when_one_passes`,
   `guard::tests::looms_guard_any_short_circuits_on_first_pass`,
   `guard::tests::looms_guard_any_errors_when_all_error`, and
   `guard::tests::looms_guard_any_empty_errors` (4 tests; the empty-list test
   asserts only `is_some()`, not the message; body at `guard.rs`).

5. **`LOOM-guard-not` — `not` inverts both outcomes.** `not(pass)` returns
   `Some("guard passed (negated)")` (message at `guard.rs`; the test asserts
   only `is_some()`); `not(error)` returns `None`; `not(not(pass))` returns
   `None`, because the inner negation yields `Some` and the outer maps `Some` to
   `None`. Tests: `guard::tests::looms_guard_not_inverts_pass_to_error`,
   `guard::tests::looms_guard_not_inverts_error_to_pass`, and
   `guard::tests::looms_guard_not_not_passes_when_original_passes` (3 tests;
   body at `guard.rs`).

6. **`LOOM-effects` — effect names keep their order.** For an open row,
   `WayOut::Open::effects` is a copy of the row's `effects`, in the same
   order. Test: `looms_ladder_way_out_moves_by_the_one_open_row` in
   `crates/core/tests/way_out.rs` (the row's `["write"]` comes back).

   Core's part of `LOOM-effects` stops at ordering and returning the names.
   `step` in `loom-engine` returns each as an envelope produced, and a host
   carries it out (decision 0013); both are non-goals here.

7. **`LOOM-envelope-fields` — all seven required fields are present; six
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

8. **`LOOM-manifest` — all manifest fields survive JSON.** A
    `LoomManifest` constructed with `name`, `id`, `consumes`, `produces`,
    `gate`, and `endpoint` serializes and deserializes with all six values
    unchanged. Test: `types::tests::looms_manifest_serializes_all_fields`.

## Illegal states

These are values that cannot be constructed in safe Rust because of the type
definitions. They are compile-time facts, not runtime checks.

| Illegal state | How the type system prevents it | Evidence |
|---|---|---|
| A `WayOut` that both moves and stays, or an `Open` with no target/effects | `WayOut` is an enum with two exclusive variants; `Open` has required `event: String`, `new_state: String` and `effects: Vec<String>` fields | `crates/core/src/types.rs` |
| An `Open` carrying a `&'static str` where a `String` is required (or vice versa) | The fields are concrete `String`/`Vec<String>`, not generic over `AsRef<str>` | `crates/core/src/types.rs` |
| A `way_out` call that calls `Stateful::set_state` or takes `&mut R` | `way_out` takes `record: &R`; `Stateful::set_state` requires `&mut self`, so `way_out` cannot call it | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |
| A `Transition` row missing `guard`, `to`, or `effects` | `Transition` has no `Default` and no `Option<Option<..>>` trick; all five fields are required in a struct literal, and `guard`/`to` are the only optional fields | `crates/core/src/types.rs` |
| A transition name that borrows data it does not own | `from` and `event` are `String`, `to` is `Option<String>`, `effects` is `Vec<String>`: a row owns its names, so a table can be built at run time from a definition | `crates/core/src/types.rs` |
| A guard, table, record, and params with mismatched types | `Guard<R, P>` is the field type in `Transition<R, P>`, and `way_out<R: Stateful, P>` takes `&[Transition<R, P>]` with `record: &R` and `params: &P`; one call admits only one `R` and one `P` | `crates/core/src/types.rs`, `crates/core/src/walk.rs` |
| A guard that writes through `&mut` to the record, the input or params | The guard is `Fn(&R, Option<&Envelope>, &P, Times) -> Option<String> + Send + Sync`; safe code cannot obtain `&mut` from a shared reference, so direct writes do not compile (interior mutability is a failure class, not prevented) | `crates/core/src/types.rs` |
| A guard closure that needs `FnMut` or `FnOnce` state | The bound is `Fn`, not `FnMut` or `FnOnce` | `crates/core/src/types.rs` |
| A guard that is not `'static` (borrows the caller's stack) | `Guard` is `Box<dyn Fn(..)>`, which defaults to `+ 'static`; combinators also state `R: 'static, P: 'static` | `crates/core/src/types.rs`, `crates/core/src/guard.rs` |
| Calling a guard, or reading `guard`/`to`, without a matching record type | `Transition::guard` and `Transition::to` are only reachable through a `Transition<R, P>` produced for the same `R` that `way_out` is given | `crates/core/src/types.rs` |
| An `Envelope` with a missing required field | None of its seven required fields is `Option` or has `#[serde(default)]`; struct literals must supply all fields and serde decoding rejects missing ones. `input` is optional and defaults to none | `crates/core/src/types.rs` |
| A `LoomManifest` with a missing field | All six fields are required `String`/`Vec<String>` values | `crates/core/src/types.rs` |
| A record passed to `way_out` that has no state at all | `way_out<R: Stateful>` requires `R: Stateful`, hence a `state(&self) -> &str` implementation | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |

What the types do **not** prevent (these are legal values; see the failure
classes for detection):

- **`Transition::to` naming a state that no row's `from` matches.** `to` is an
  arbitrary `String`; core has no state registry, so this compiles and
  `way_out` may return `Open` toward a state nothing leaves. (This is the one
  illegal-looking state the type system does not cover.)
- `from`, `event`, or `to` typos, duplicate matching rows, an empty table, a
  table with dead rows, and a table with no path out of a state.
- An `effects` name that no leaf carries out, or an effect declared on a row
  whose `to` is `None` (never returned, because `way_out` passes over that
  row).
- A `Stateful::state()` value that does not appear in any `from`.
- An unsupported `Envelope::schema_version`.
- A guard that panics, blocks, or is impure through interior mutability or a
  global.
- Extra JSON fields on an `Envelope`: serde ignores unknown fields by default
  (no `deny_unknown_fields` attribute at `types.rs`).

## Failure classes

| Class | Symptom | Where/how it is detected | Evidence |
|---|---|---|---|
| Guard error | The row is closed: `way_out` tries the next row from the record's state, and returns `WayOut::Stays` when none is open. The guard's reason is not returned | The caller sees the record stay; `looms_ladder_way_out_stays_when_no_row_is_open` | `crates/core/src/walk.rs` |
| No row from the state | `WayOut::Stays`, which is not an error | The caller sees the record stay | `crates/core/src/walk.rs` |
| State typo / dead end | `way_out` may return `Open` to a state no row leaves, where the record then stays | Core has no graph validator; construction in `loom-engine` checks the table | `crates/core/src/types.rs`, `crates/core/src/walk.rs` |
| Row shadowing | An earlier open row from the same state is taken and a later one is unreachable while it is open; the result looks like a valid transition | Detected only by asserting the intended target; the ladder tests prove first-open behaviour, not that the row order is correct | `crates/core/src/walk.rs` |
| Forgotten state write | `Open` is returned but the caller never calls `set_state`; the same row can be taken again and effects can be requested again | Caller's responsibility; `way_out` never calls `set_state` (it only has `&R`) | `crates/core/src/walk.rs`, `crates/core/src/types.rs` |
| Unknown effect | `Open::effects` contains a name no leaf carries out | Construction's and the host's responsibility (`loom-engine`, decisions 0015 and 0017); core only copies the names | `crates/core/src/walk.rs` |
| Guard panic | The panic unwinds out through `way_out` from the guard call; core has no `catch_unwind` | Caller/test harness sees the panic. The workspace `clippy::panic = "deny"` lint covers core's own source, not a caller-supplied `Box<dyn Fn>` | `crates/core/src/walk.rs`, `Cargo.toml` |
| Guard non-termination | `way_out` never returns; there is no timeout, deadline, or cancellation | Caller observes a hang; core has no time APIs (no `std::time`) | `crates/core/src/walk.rs` |
| Guard impurity | The same `(record, input, params, times)` can produce different outcomes across calls via `RefCell`, atomics, or globals | Not detected; the `Fn` signature only blocks direct `&mut` writes | `crates/core/src/types.rs` |
| Envelope decode failure | Missing required field or wrong JSON type produces `serde_json::Error` at the parse site | Caller's parse boundary; core tests cover only successful round trips | `crates/core/src/types.rs` |
| Schema-version mismatch | Any `u32` is accepted; no compatibility check exists | Consumer policy, not core; `schema_version` is carried but never compared | `crates/core/src/types.rs` |

## Non-goals

- **Persistence and state storage.** Core has no database, no file access, and
  no call to `Stateful::set_state`. The caller owns the record and must write
  `new_state` itself. Evidence: `grep -rn "std::fs" crates/core/src` returns
  nothing, and `way_out` takes `record: &R`.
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
core unit tests; `--test way_out` runs the ladder's tests in
`crates/core/tests/way_out.rs`.

| # | Invariant | Exact command | Expected |
|---|---|---|---|
| C1 | `LOOM-guard` `None` opens, `Some` closes | `cargo test -p loom-core --test way_out -- looms_ladder_way_out_guards_choose looms_ladder_way_out_stays` | 2 passed |
| C2 | `LOOM-guard` no guard is open, and `LOOM-effects` | `cargo test -p loom-core --test way_out looms_ladder_way_out_moves_by_the_one_open_row` | 1 passed |
| C3 | `LOOM-guard-all` short-circuits | `cargo test -p loom-core --lib guard::tests::looms_guard_all` | 4 passed |
| C4 | `LOOM-guard-any` passes on first pass | `cargo test -p loom-core --lib guard::tests::looms_guard_any` | 4 passed |
| C5 | `LOOM-guard-not` inverts | `cargo test -p loom-core --lib guard::tests::looms_guard_not` | 3 passed |
| C6 | `LOOM-envelope-fields` round trip and wire names | `cargo test -p loom-core --lib types::tests::looms_envelope` | 2 passed |
| C7 | `LOOM-manifest` round trip | `cargo test -p loom-core --lib types::tests::looms_manifest` | 1 passed |

The full core unit suite is `cargo test -p loom-core --lib` (14 tests: 3 in
`types`, 11 in `guard`). Every required section above is complete; no
placeholder text remains.

One stale code comment, not an invariant failure: the doc comments of `all`,
`any` and `not` in `guard.rs` still say "Stub — panics" above bodies that
return values. It is doc debt in the crate, not a claim in this contract.
