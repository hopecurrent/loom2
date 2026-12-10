//! The table's reader: `way_out()` tries a record's transitions, in the
//! order they are written, and takes the first that is open;
//! `way_out_after()` does the same when the state's command has ended.

use serde_json::Value;

use crate::types::{Exited, Stateful, Times, Transition, WayOut};

/// **`LOOM-ladder`.** The way out a step takes for one record at the times `at`:
/// the time now and the time the record entered its state, both in Unix
/// milliseconds. A bare time is a record that has only just entered.
///
/// The rows whose `from` is exactly the record's state are a ladder: they
/// are tried in the order the table writes them, and the first that is open
/// is taken. A row with no guard is open.
///
/// - a row is open: [`WayOut::Open`], carrying the first such row's `event`,
///   its target state, and why it is open ([`Transition::opened`]). Two rows open for one record is not an error;
///   the one written first is taken;
/// - no row is open: [`WayOut::Stays`]. A guard that errors is not an error
///   here; the record waits where it is.
///
/// **`LOOM-exit`.** A row after the state's command (`exited` is `Some`) is
/// never open here: no command has ended in this try. [`way_out_after`] is
/// the try that is told how one ended.
///
/// Only the order of the rows out of one state matters: where the rows of
/// one state stand among the rows of another decides nothing.
///
/// At most one transition is returned, so a step that calls this once for
/// each record always ends.
pub fn way_out<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    ladder(table, record, None, None, params, at.into())
}

/// **`LOOM-exit`** / **`LOOM-ladder`.** The way out a step takes for one
/// record when its state's command ended as `exited`, at the times `at`.
///
/// The ladder of the record's state is tried in the order written, as
/// [`way_out`] tries it. A row after the command (`exited`
/// is `Some(e)`) is open when `e` is how the command ended and its guard
/// passes; a row with no guard passes. A row with `exited: None` is tried
/// as [`way_out`] tries it. Which rows a state with a command may have at
/// all is not this function's to say.
///
/// **`LOOM-query`.** `came_back` is what the state's `query` brought back,
/// when it did: each guard is handed it for this one try, and nothing of
/// it is kept. [`way_out`] hands none.
pub fn way_out_after<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    exited: Exited,
    came_back: Option<&Value>,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    ladder(table, record, Some(exited), came_back, params, at.into())
}

/// The one loop of [`way_out`] and [`way_out_after`]: the first open row out
/// of the record's state, where a row after a command is open only when
/// `exited` is how it says the command ended. Each guard is handed
/// `came_back`.
fn ladder<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    exited: Option<Exited>,
    came_back: Option<&Value>,
    params: &P,
    at: Times,
) -> WayOut {
    for row in table {
        if row.from != record.state() {
            continue;
        }
        if row.exited.is_some() && row.exited != exited {
            continue;
        }
        let open = row
            .guard
            .as_ref()
            .is_none_or(|guard| guard(record, came_back, params, at).is_none());
        if open {
            return WayOut::Open {
                event: row.event.clone(),
                new_state: row.to.clone(),
                reason: row.opened(),
            };
        }
    }
    WayOut::Stays
}
