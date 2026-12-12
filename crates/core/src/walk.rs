//! The table's reader: `way_out()` tries a record's transitions, in the
//! order they are written, and takes the first that is open;
//! `way_out_after()` does the same when the state's command has ended.

use serde_json::Value;

use crate::types::{Exited, Times, Transition, WayOut};

/// **`STOE-ladder`.** The way out a step takes for one record, in `state`,
/// at the times `at`: the time now and the time the record entered its
/// state, both in Unix milliseconds. A bare time is a record that has only
/// just entered.
///
/// The state is handed in beside the record, never read from it: whoever
/// holds the record keeps its state (decision 0025, point 8), and a field
/// of the record named `state` is a field like any other.
///
/// The rows whose `from` is exactly `state` are a ladder: they
/// are tried in the order the table writes them, and the first that is open
/// is taken. A row with no guard is open.
///
/// - a row is open: [`WayOut::Open`], carrying the first such row's `event`,
///   its target state, and why it is open ([`Transition::opened`]). Two rows open for one record is not an error;
///   the one written first is taken;
/// - no row is open: [`WayOut::Stays`]. A guard that errors is not an error
///   here; the record waits where it is.
///
/// **`STOE-exit`.** A row after the state's command (`exited` is `Some`) is
/// never open here: no command has ended in this try. [`way_out_after`] is
/// the try that is told how one ended.
///
/// Only the order of the rows out of one state matters: where the rows of
/// one state stand among the rows of another decides nothing.
///
/// At most one transition is returned, so a step that calls this once for
/// each record always ends.
pub fn way_out<R, P>(
    table: &[Transition<R, P>],
    state: &str,
    record: &R,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    opened(
        table,
        open_row(table, state, record, None, None, params, at),
    )
}

/// **`STOE-exit`** / **`STOE-ladder`.** The way out a step takes for one
/// record in `state` when that state's command ended as `exited`, at the
/// times `at`.
///
/// The ladder of `state` is tried in the order written, as
/// [`way_out`] tries it. A row after the command (`exited`
/// is `Some(e)`) is open when `e` is how the command ended and its guard
/// passes; a row with no guard passes. A row with `exited: None` is tried
/// as [`way_out`] tries it. Which rows a state with a command may have at
/// all is not this function's to say.
///
/// **`STOE-query`.** `came_back` is what the state's `query` brought back,
/// when it did: each guard is handed it for this one try, and nothing of
/// it is kept. [`way_out`] hands none.
pub fn way_out_after<R, P>(
    table: &[Transition<R, P>],
    state: &str,
    record: &R,
    exited: Exited,
    came_back: Option<&Value>,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    let row = open_row(table, state, record, Some(exited), came_back, params, at);
    opened(table, row)
}

/// **`STOE-ladder`** / **`STOE-exit`.** Where the row [`way_out`] or
/// [`way_out_after`] would take stands in `table`, counted from 0; `None`
/// when none is open. `exited` is how the state's command ended, for the
/// try after it, and `None` for any other try. What a weave wrote of the
/// way out taken is found by it (decision 0039).
pub fn open_row<R, P>(
    table: &[Transition<R, P>],
    state: &str,
    record: &R,
    exited: Option<Exited>,
    came_back: Option<&Value>,
    params: &P,
    at: impl Into<Times>,
) -> Option<usize> {
    let at = at.into();
    table.iter().position(|row| {
        row.from == state
            && (row.exited.is_none() || row.exited == exited)
            && row
                .guard
                .as_ref()
                .is_none_or(|guard| guard(record, came_back, params, at).is_none())
    })
}

/// The way out that is row `row` of `table`, as [`open_row`] found it.
fn opened<R, P>(table: &[Transition<R, P>], row: Option<usize>) -> WayOut {
    match row.and_then(|index| table.get(index)) {
        Some(row) => WayOut::Open {
            event: row.event.clone(),
            new_state: row.to.clone(),
            reason: row.opened(),
        },
        None => WayOut::Stays,
    }
}
