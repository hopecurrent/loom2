//! The table's reader: `way_out()` tries a record's transitions, in the
//! order they are written, and takes the first that is open.

use crate::types::{Input, Stateful, Times, Transition, WayOut};

/// **`LOOM-ladder`.** The way out a step takes for one record at the times `at`:
/// the time now and the time the record entered its state, both in Unix
/// milliseconds. A bare time is a record that has only just entered.
///
/// **`LOOM-input`.** `input` is the record that arrived for this one try,
/// when one did: each guard is handed it, and nothing of it is kept.
///
/// The rows whose `from` is exactly the record's state are a ladder: they
/// are tried in the order the table writes them, and the first that is open
/// is taken. A row with no guard is open.
///
/// - a row is open: [`WayOut::Open`], carrying the first such row's `event`,
///   target state and effects. Two rows open for one record is not an error;
///   the one written first is taken;
/// - no row is open: [`WayOut::Stays`]. A guard that errors is not an error
///   here; the record waits where it is.
///
/// Only the order of the rows out of one state matters: where the rows of
/// one state stand among the rows of another decides nothing.
///
/// A row with no target state is never tried. At most one transition is
/// returned, so a step that calls this once for each record always ends.
pub fn way_out<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    input: Option<Input<'_>>,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    let at = at.into();
    for row in table {
        let Some(new_state) = &row.to else {
            continue;
        };
        if row.from != record.state() {
            continue;
        }
        let open = row
            .guard
            .as_ref()
            .is_none_or(|guard| guard(record, input, params, at).is_none());
        if open {
            return WayOut::Open {
                event: row.event.clone(),
                new_state: new_state.clone(),
                effects: row.effects.clone(),
            };
        }
    }
    WayOut::Stays
}
