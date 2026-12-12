//! stoe-core — the pure part of stoe: the types, the table's reader, the
//! guard combinators and the expressions a weave's conditions are written
//! in. No IO and no clock: the times a guard reads are handed to it.
//! `step`, the store and construction are `stoe-engine`'s
//! (`design/seams/core.md`).
//!
//! - `types`: the types every stoe shares.
//! - `walk`: the table's reader, `way_out()` and `way_out_after()`.
//! - `guard`: the combinators `all`, `any` and `not`.
//! - `expr`: the expressions a guard or a condition is built from.

mod expr;
mod guard;
mod types;
mod walk;

pub use expr::{Expr, Op};
pub use guard::{all, any, not};
pub use types::{Exited, Guard, Opened, StoeManifest, Times, Transition, WayOut};
pub use walk::{open_row, way_out, way_out_after};
