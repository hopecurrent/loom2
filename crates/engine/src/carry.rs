//! What a weave says its events carry of a record (decision 0039).
//!
//! A weave may name fields of the record, under `event` at its top: every
//! event about a record carries them. A way out may have an `event` too,
//! its name and more fields, said on the move that takes it. A field is
//! named as a condition names it, by its name at the record's top level;
//! its value is carried whole, whatever JSON it is, and a field the record
//! has not is left out (points 6 to 10). Nothing here says where an event
//! goes: that is the host's.

use serde::Serialize;
use serde_json::{Map, Value};

/// The named fields of a record and their values, as an event carries them.
pub type Carried = Map<String, Value>;

/// A way out's `event` (decision 0039, point 6): the name of the move, and
/// the fields it carries beside those the weave names at its top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayEvent {
    /// The move's name: an event's `data.event`, never its `type`.
    pub name: String,
    /// The fields the move carries more.
    pub fields: Vec<String>,
}

/// What a stol's events carry of its records, as its weave says. The
/// default carries nothing: a weave with no `event` says what it said
/// before decision 0039.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Carry {
    /// The fields every event about a record carries: the weave's top
    /// `event`.
    pub fields: Vec<String>,
    /// For each row of the stol's table, in its order, the `event` of its
    /// way out, when it has one.
    pub ways: Vec<Option<WayEvent>>,
}

/// What carries nothing, for a stol built with no [`Carry`].
pub(crate) static NOTHING: Carry = Carry {
    fields: Vec::new(),
    ways: Vec::new(),
};

impl Carry {
    /// The `event` of the way out that is row `row` of the table, when it
    /// has one.
    #[must_use]
    pub fn way(&self, row: usize) -> Option<&WayEvent> {
        self.ways.get(row).and_then(Option::as_ref)
    }

    /// The fields of `record` the weave names at its top, and `more`, with
    /// their values: those `record` has, by name. Empty when
    /// `record` is not a JSON object.
    #[must_use]
    pub fn carried(&self, record: &Value, more: &[String]) -> Carried {
        let Value::Object(record) = record else {
            return Carried::new();
        };
        self.fields
            .iter()
            .chain(more)
            .filter_map(|field| {
                record
                    .get(field)
                    .map(|value| (field.clone(), value.clone()))
            })
            .collect()
    }

    /// [`carried`](Self::carried) of a record held as `R`: it is written as
    /// JSON only when a field is named, so a weave that names none costs
    /// nothing. A record that cannot be written carries nothing.
    #[must_use]
    pub fn of<R: Serialize>(&self, record: &R, more: &[String]) -> Carried {
        if self.fields.is_empty() && more.is_empty() {
            return Carried::new();
        }
        serde_json::to_value(record)
            .map(|record| self.carried(&record, more))
            .unwrap_or_default()
    }
}
